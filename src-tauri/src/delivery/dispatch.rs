use super::workspace_paths::{canonical_workspace, overlaps};
use super::{
    execute, prepare_run, run_dir, save, DeliveryRun, NewDeliveryRun, Provider, Workspace,
};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

const MAX_BATCH_SIZE: usize = 4;

struct QueuedTeam {
    directory: PathBuf,
    data_dir: PathBuf,
    run: DeliveryRun,
    providers: Vec<Provider>,
}

#[derive(Default)]
struct Queue {
    active: Vec<PathBuf>,
    waiting: Vec<QueuedTeam>,
}

#[derive(Clone, Default)]
pub struct Dispatcher {
    queue: Arc<Mutex<Queue>>,
}

struct Claim {
    directory: PathBuf,
    dispatcher: Dispatcher,
}

impl Drop for Claim {
    fn drop(&mut self) {
        {
            let mut queue = self
                .dispatcher
                .queue
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            queue.active.retain(|path| path != &self.directory);
        }
        self.dispatcher.launch_ready();
    }
}

impl Dispatcher {
    pub fn stop_team(&self, data_dir: &Path, id: &str) -> Result<super::room::Room, String> {
        let run = super::load(data_dir, id)?;
        if run.team.is_none() || run.status.is_terminal() {
            return Err("只能停止活跃的团队任务".into());
        }
        // Serialize with launch_ready: either remove a waiting job, or signal its owner.
        let mut queue = self.queue.lock().map_err(|_| "工作区锁定失败")?;
        super::room::request_stop(id)?;
        if let Some(i) = queue.waiting.iter().position(|job| job.run.id == id) {
            let mut interrupted = queue.waiting[i].run.clone();
            interrupted.status = super::DeliveryStatus::Interrupted;
            interrupted.error = Some("用户在排队期间停止了任务".into());
            interrupted.finished_at = Some(super::now());
            super::touch(&mut interrupted);
            save(&interrupted, data_dir)?;
            queue.waiting.remove(i);
            drop(queue);
            super::room::finish_run(data_dir, id, interrupted.status);
            self.launch_ready();
        } else {
            drop(queue);
        }
        super::room::snapshot(data_dir, id)
    }

    pub(super) fn schedule_team(
        &self,
        data_dir: &Path,
        run: DeliveryRun,
        providers: &[Provider],
    ) -> Result<DeliveryRun, String> {
        let directory = canonical_workspace(Path::new(&run.workspace_path))?;
        let mut queue = self.queue.lock().map_err(|_| "工作区锁定失败")?;
        save(&run, data_dir)?;
        let queued = run.clone();
        queue.waiting.push(QueuedTeam {
            directory,
            data_dir: data_dir.to_owned(),
            run,
            providers: providers.to_vec(),
        });
        drop(queue);
        self.launch_ready();
        Ok(queued)
    }

    // Waiting tasks hold no thread. An unrelated project can start immediately,
    // while overlapping projects keep their submission order.
    fn launch_ready(&self) {
        let mut queue = self.queue.lock().unwrap_or_else(|e| e.into_inner());
        let mut ready = Vec::new();
        for job in std::mem::take(&mut queue.waiting) {
            if queue
                .active
                .iter()
                .chain(queue.waiting.iter().map(|j| &j.directory))
                .any(|path| overlaps(path, &job.directory))
            {
                queue.waiting.push(job);
            } else {
                queue.active.push(job.directory.clone());
                ready.push(job);
            }
        }
        drop(queue);
        for job in ready {
            let claim = Claim {
                directory: job.directory.clone(),
                dispatcher: self.clone(),
            };
            tauri::async_runtime::spawn_blocking(move || {
                let _claim = claim;
                let QueuedTeam {
                    directory,
                    data_dir,
                    mut run,
                    providers,
                } = job;
                if canonical_workspace(Path::new(&run.workspace_path))
                    .ok()
                    .as_ref()
                    != Some(&directory)
                {
                    run.status = super::DeliveryStatus::Failed;
                    run.error = Some("排队期间工作区路径已改变".into());
                    run.finished_at = Some(super::now());
                    super::touch(&mut run);
                    let _ = save(&run, &data_dir);
                    super::room::finish_run(&data_dir, &run.id, run.status);
                } else {
                    execute(&data_dir, run, providers);
                }
            });
        }
    }
    fn claim(&self, runs: &[DeliveryRun]) -> Result<Vec<Claim>, String> {
        let paths = runs
            .iter()
            .map(|r| canonical_workspace(Path::new(&r.workspace_path)))
            .collect::<Result<Vec<_>, _>>()?;
        let mut queue = self.queue.lock().map_err(|_| "工作区锁定失败")?;
        for (i, path) in paths.iter().enumerate() {
            if queue
                .active
                .iter()
                .chain(queue.waiting.iter().map(|job| &job.directory))
                .chain(&paths[..i])
                .any(|other| overlaps(other, path))
            {
                return Err(format!(
                    "子项目 {} 的工作区与同批或正在运行的交付重叠：{}",
                    i + 1,
                    runs[i].workspace_path
                ));
            }
        }
        queue.active.extend(paths.iter().cloned());
        Ok(paths
            .into_iter()
            .map(|directory| Claim {
                directory,
                dispatcher: self.clone(),
            })
            .collect())
    }

    fn prepare(
        &self,
        data_dir: &Path,
        inputs: Vec<NewDeliveryRun>,
        workspaces: &[Workspace],
        providers: &[Provider],
    ) -> Result<Vec<(DeliveryRun, Claim)>, String> {
        if !(1..=MAX_BATCH_SIZE).contains(&inputs.len()) {
            return Err(format!("每次派发需要 1 至 {MAX_BATCH_SIZE} 个子项目"));
        }
        let batch_id = (inputs.len() > 1).then(|| uuid::Uuid::new_v4().to_string());
        let mut runs = Vec::with_capacity(inputs.len());
        for (i, input) in inputs.into_iter().enumerate() {
            let mut run = prepare_run(input, workspaces, providers)
                .map_err(|e| format!("子项目 {}：{e}", i + 1))?;
            run.batch_id = batch_id.clone();
            runs.push(run);
        }
        let claims = self.claim(&runs)?;

        // Reserve fresh directories before writing. Only directories allocated by
        // this submission are eligible for rollback. No CLI has started yet.
        fs::create_dir_all(data_dir.join("deliveries")).map_err(|e| e.to_string())?;
        let mut allocated = Vec::new();
        for run in &runs {
            let directory = run_dir(data_dir, &run.id);
            let result = fs::create_dir(&directory)
                .map_err(|e| e.to_string())
                .and_then(|_| {
                    allocated.push(directory);
                    save(run, data_dir)
                });
            if let Err(mut error) = result {
                for path in allocated {
                    if let Err(e) = fs::remove_dir_all(&path) {
                        error.push_str(&format!("；清理 {} 失败：{e}", path.display()));
                    }
                }
                return Err(error);
            }
        }
        Ok(runs.into_iter().zip(claims).collect())
    }

    pub fn start(
        &self,
        data_dir: &Path,
        inputs: Vec<NewDeliveryRun>,
        workspaces: &[Workspace],
        providers: &[Provider],
    ) -> Result<Vec<DeliveryRun>, String> {
        let prepared = self.prepare(data_dir, inputs, workspaces, providers)?;
        let mut runs = Vec::with_capacity(prepared.len());
        for (run, claim) in prepared {
            runs.push(run.clone());
            let data_dir = data_dir.to_path_buf();
            let providers = providers.to_vec();
            tauri::async_runtime::spawn_blocking(move || {
                let _claim = claim;
                execute(&data_dir, run, providers);
            });
        }
        Ok(runs)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::delivery::tests::{e2e_input, e2e_workspace};
    use std::sync::Barrier;
    use std::thread;

    struct Projects {
        root: PathBuf,
        workspaces: Vec<Workspace>,
        providers: Vec<Provider>,
    }

    impl Projects {
        fn new() -> Self {
            let root = std::env::temp_dir().join(format!("dispatch-test-{}", uuid::Uuid::new_v4()));
            let workspaces = ["ui", "ui-lib", "ui/child", "ui-lib/../ui"]
                .iter()
                .map(|name| {
                    let path = root.join(name);
                    fs::create_dir_all(&path).unwrap();
                    let mut ws = e2e_workspace(&path);
                    ws.id = name.to_string();
                    ws
                })
                .collect();
            let providers = vec![Provider {
                id: "provider".into(),
                name: "Claude".into(),
                tool: "claude".into(),
                base_url: "http://127.0.0.1".into(),
                key: "test-secret".into(),
                model: Some("default-model".into()),
                wire_api: None,
                active: false,
            }];
            Self {
                root,
                workspaces,
                providers,
            }
        }

        fn job(&self, workspace: usize) -> NewDeliveryRun {
            let mut job = e2e_input(&self.providers, "exit 0", 0.25, 1);
            job.workspace_id = self.workspaces[workspace].id.clone();
            job.worker.model = Some(format!("model-{workspace}"));
            job
        }

        fn prepare(
            &self,
            dispatcher: &Dispatcher,
            inputs: Vec<NewDeliveryRun>,
        ) -> Result<Vec<(DeliveryRun, Claim)>, String> {
            dispatcher.prepare(&self.root, inputs, &self.workspaces, &self.providers)
        }
    }

    impl Drop for Projects {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.root);
        }
    }

    #[test]
    fn invalid_batches_have_no_runs_and_leave_no_claims() {
        let p = Projects::new();
        let d = Dispatcher::default();
        let mut invalid = p.job(1);
        invalid.worker.provider_id = "missing".into();
        for inputs in [
            vec![],
            vec![p.job(0); 5],
            vec![p.job(0), invalid],
            vec![p.job(0), p.job(0)],
            vec![p.job(0), p.job(2)],
            vec![p.job(2), p.job(0)],
            vec![p.job(0), p.job(3)],
        ] {
            assert!(p.prepare(&d, inputs).is_err());
            assert!(crate::delivery::list(&p.root).is_empty());
        }
        let runs = p.prepare(&d, vec![p.job(0), p.job(1)]).unwrap();
        assert!(runs[0].0.batch_id.is_some());
        assert_eq!(runs[0].0.batch_id, runs[1].0.batch_id);
        assert_eq!(runs[1].0.worker.model.as_deref(), Some("model-1"));
        assert_eq!(runs[1].0.leader.model.as_deref(), Some("default-model"));
        assert!(p.prepare(&d, vec![p.job(2)]).is_err());
        drop(runs);
        assert!(p.prepare(&d, vec![p.job(2)]).unwrap()[0]
            .0
            .batch_id
            .is_none());
    }

    #[test]
    fn simultaneous_submissions_cannot_reserve_the_same_workspace_twice() {
        let p = Projects::new();
        let d = Dispatcher::default();
        let barrier = Barrier::new(2);
        thread::scope(|scope| {
            let submit = || {
                barrier.wait();
                p.prepare(&d, vec![p.job(0)])
            };
            let a = scope.spawn(submit);
            let b = scope.spawn(submit);
            let results = [a.join().unwrap(), b.join().unwrap()];
            assert_eq!(results.iter().filter(|r| r.is_ok()).count(), 1);
            assert_eq!(crate::delivery::list(&p.root).len(), 1);
        });
    }
}
