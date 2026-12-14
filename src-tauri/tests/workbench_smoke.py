"""Windows offline desktop QA. Only temporary mock executables; no installed AI CLI."""
import os
from pathlib import Path
import shutil
import subprocess
import sys
import time
from desktop_smoke import Qa, HERE, PROVIDER_KEY


def exercise(qa, out):
    qa.s_sanity()
    qa.s_legacy()
    assert all(ok for _, _, ok, _ in qa.results)
    design = qa.design()
    for i, node in enumerate(design['nodes']):
        tool = ['claude', 'claude', 'codex', 'kimi', 'claude'][i]
        node['name'] = ['项目负责人', '前端工程师', '后端工程师', '文档管理', '独立审核'][i]
        node['agent'].update(tool=tool, provider_id='qa-'+tool, model=['planner', 'ui-model', 'api-model', 'docs-model', 'reviewer'][i])
        if tool != 'claude':
            qa.ok('upsert_provider', {'provider': {
                'id':'qa-'+tool,'name':'Test '+tool,'tool':tool,'model':node['agent']['model'],
                'base_url':f'http://127.0.0.1:{qa.port}', 'key':PROVIDER_KEY, 'active':False, 'wire_api':None}})
    qa.ok('save_team_design', {'workspaceId':'qa-ws','design':design})
    page = qa.page
    page.set_default_timeout(16000)
    page.evaluate("localStorage.setItem('appLanguage','zh-CN');localStorage.setItem('studio.workspace','qa-ws'); location.hash='#/'")
    page.reload(wait_until='domcontentloaded')
    page.locator('.room-empty-main button').click()
    page.locator('.brief-goal textarea').fill('订单 CSV 导出与权限校验')
    assert page.locator('.brief-modes input').nth(1).is_checked()
    page.get_by_text('本地检查通过', exact=False).wait_for()
    page.locator('.brief-modes input').last.check()
    page.locator('.brief-goal textarea').scroll_into_view_if_needed()
    page.locator('.brief-scroll').evaluate('(el) => el.scrollTop=0')
    assert page.locator('.af-brief').evaluate('(el) => el.querySelector(".brief-scroll").getBoundingClientRect().bottom <= el.querySelector("footer").getBoundingClientRect().top')
    page.screenshot(path=str(out/'brief.png'))
    page.locator('.brief-preview').click()
    page.wait_for_function('''() => {
        const el = document.querySelector('.brief-command input');
        const box = el.getBoundingClientRect(), area = el.closest('.brief-scroll').getBoundingClientRect();
        return document.activeElement === el && box.bottom <= area.bottom && box.top >= area.top;
    }''', timeout=3000)
    page.screenshot(path=str(out/'command.png'))
    page.locator('.af-brief button[type=submit]').click()
    page.locator('.room-decision').wait_for()
    rid = page.locator('.desk-tasks').input_value()
    room = qa.room(rid)
    assert len(room['gates'])==2 and len(room['assignments'])==3
    page.locator('.room-member').nth(1).click()
    page.locator('.desk-options button').first.click()
    editor = page.locator('.room-addressed-composer textarea')
    assert editor.input_value() == '全部筛选结果'
    editor.fill('全部筛选结果，保留中文列名')
    page.screenshot(path=str(out/'guided.png'))
    assert page.locator('.desk-actions').bounding_box()['height'] < 55
    assert page.locator('.room-conversation').evaluate('(el) => el.scrollWidth <= el.clientWidth + 1')
    page.locator('.room-addressed-composer button').click()
    page.locator('.room-member').nth(2).click()
    page.locator('.room-decision button').last.click()
    qa.wait_room(rid, lambda r: r['waiting_node']=='gamma', timeout=20)
    page.locator('.room-member').nth(3).click()
    page.locator('.room-decision').wait_for()
    page.locator('.room-decision button').last.click()
    run = qa.wait_terminal(rid,timeout=20)
    assert run['status']=='passed', run.get('error')
    assert run['assurance'] == 'verified'
    assert not run['cost_complete']
    assert not run['usage']['reported']
    report = Path(qa.ok('export_delivery', {'id':rid, 'outDir':str(qa.project.parent)}))
    for path in [report,report.with_suffix('.json')]:
        body = path.read_text(encoding='utf-8')
        assert 'GET /orders/export' in body and PROVIDER_KEY not in body
    assert '已纳入的上游摘要' in report.read_text(encoding='utf-8')
    assert run['attempts'][0]['verification']['exit_code']==0
    assert run['attempts'][0]['review']['final_text'].endswith('DELIVERY_VERDICT: PASS')
    members = run['attempts'][0]['members']
    assert {m['evidence']['tool'] for m in members} == {'claude','codex','kimi'}
    assert {h['from'] for h in members[-1]['handoffs']} == {'alpha','beta'}
    assert all(PROVIDER_KEY not in x for x in [str(run), qa.sidecar_text(rid)])
    assert qa.user_events(qa.room(rid),'全部筛选结果，保留中文列名')[0]['delivery']=='included'
    page.locator('.desk-finish').wait_for()
    page.reload(wait_until='domcontentloaded')
    page.locator('.room-review-text').wait_for()
    page.screenshot(path=str(out/'evidence.png'))
    qa.screenshot_task_room(rid,out/'activity.png')
    page.locator('.desk-assignments summary').click()
    assert 'GET /orders/export' in page.locator('.desk-assignments').inner_text()
    page.screenshot(path=str(out/'handoff.png'))
    page.locator('.desk-finish button').click()
    assert page.locator('.brief-goal textarea').input_value() == run['objective']
    assert len(qa.ok('list_delivery_runs')) == 2
    # Reusing a result must still require a new explicit launch. Stop both a
    # waiting job and the active job, without dispatching either worker group.
    page.locator('.af-brief button[type=submit]').click()
    page.locator('.room-decision').wait_for()
    active = page.locator('.desk-tasks').input_value()
    queued = qa.ok('publish_team_task', {'workspaceId':'qa-ws','objective':'排队停止测试','design':design})
    qa.ok('stop_team_task',{'runId':queued['id']})
    cancelled=qa.wait_terminal(queued['id'],timeout=6)
    assert cancelled['status']=='interrupted' and not cancelled['plan']
    page.locator('.room-conversation-head .desk-stop').click()
    assert qa.room(active)['can_send']
    page.locator('[role=dialog] .desk-stop').click()
    interrupted = qa.wait_terminal(active,timeout=10)
    assert interrupted['status']=='interrupted' and not interrupted['attempts'][0].get('members', [])
    assert not qa.room(active)['can_send']
    # Automatic mode, stop during a slow worker: never release a sibling's
    # workspace early and never launch the downstream or pretend it passed.
    slow = qa.ok('publish_team_task', {'workspaceId':'qa-ws','objective':'WAIT_FOR_STOP','design':design})
    qa.wait_room(slow['id'],lambda r: any(e['node_id']=='alpha' and '开始执行' in e['text'] for e in r['events']),timeout=15)
    end = time.monotonic()+10
    while not (qa.project/'alpha'/'started').exists() and time.monotonic()<end:
        time.sleep(0.1)
    assert (qa.project/'alpha'/'started').is_file()
    stopping=qa.ok('stop_team_task',{'runId':slow['id']})
    assert stopping['stopping'] and not stopping['can_send']
    stopped=qa.wait_terminal(slow['id'],timeout=15)
    assert stopped['status']=='interrupted'
    attempt=stopped['attempts'][0]
    assert attempt['verification'] is None and attempt['review'] is None
    assert any(m['node_id']=='alpha' and m['evidence']['success'] for m in attempt['members'])
    assert all(m['node_id']!='gamma' for m in attempt['members'])
    assert (qa.project/'alpha'/'ended').is_file()
    # A failing deterministic check must bypass review. On the next attempt
    # the same worker must still have its decision, without another user event.
    (qa.project / 'verify-once.cjs').write_text(
        "const fs = require('fs'); if (!fs.existsSync('retry.flag')) {"
        "fs.writeFileSync('retry.flag', '1'); process.exit(7); } require('./verify.cjs');",
        encoding='utf-8',
    )
    retry_design = {**design, 'verification_command': 'node verify-once.cjs',
                    'budget': {**design['budget'], 'max_attempts': 2}}
    retry = qa.ok('publish_team_task', {'workspaceId': 'qa-ws', 'objective': '返工与决定保留',
                                         'design': retry_design, 'interaction': 'guided'})['id']
    for attempt_no in (1, 2):
        qa.wait_room(retry, lambda r: len(r['gates']) == 2, timeout=15)
        if attempt_no == 1:
            qa.send(retry, 'alpha', '保留中文列名')
        else:
            qa.ok('continue_task', {'runId': retry, 'nodeId': 'alpha'})
        qa.ok('continue_task', {'runId': retry, 'nodeId': 'beta'})
        qa.wait_room(retry, lambda r: r['waiting_node'] == 'gamma', timeout=15)
        qa.ok('continue_task', {'runId': retry, 'nodeId': 'gamma'})
    retried = qa.wait_terminal(retry, timeout=15)
    assert retried['status'] == 'passed', retried.get('error')
    first, second = retried['attempts']
    assert first['verification']['exit_code'] == 7 and first['review'] is None
    assert second['verification']['exit_code'] == 0
    assert second['review']['final_text'].endswith('DELIVERY_VERDICT: PASS')
    assert len(qa.user_events(qa.room(retry), '保留中文列名')) == 1
    # All-Prompt fallback after a shell failure; structured reviewer feedback
    # and a failed worker should instead invalidate only the affected paths.
    assert not second.get('reused') and len(second['members']) == 3
    for title in ('订单导出 · 协作验收', '故障隔离'):
        check = {**design, 'budget': {**design['budget'], 'max_attempts': 2}}
        if title == '故障隔离':
            check['verification_command'] = None
        key = qa.ok('publish_team_task', {'workspaceId': 'qa-ws', 'objective': title,
                                          'design': check, 'interaction': 'decisions'})['id']
        waiting = qa.wait_room(key, lambda r: r['waiting_node'] == 'alpha', timeout=15)
        assert [g['node_id'] for g in waiting['gates']] == ['alpha']
        qa.send(key, 'alpha', '保留中文列名')
        result = qa.wait_terminal(key, timeout=20)
        assert result['status'] == 'passed', result.get('error')
        first, second = result['attempts']
        if title == '故障隔离':
            assert result['assurance'] == 'review_only'
            assert second['reused'] == {'alpha': 1}
            assert [m['node_id'] for m in second['members']] == ['beta', 'gamma']
            assert first['review'] is None and second['verification'] is None
        else:
            assert result['assurance'] == 'verified'
            assert second['reused'] == {'alpha': 1, 'beta': 1}
            assert [m['node_id'] for m in second['members']] == ['gamma']
            assert second['verification']['success'] and second['review']['success']
            exchange, = first['exchanges']
            assert exchange['to'] == 'beta' and exchange['from'] == 'alpha'
            assert exchange['applied_by'] == first['members'][-2]['evidence']['id']
            assert 'filter 和 sort' in second['members'][0]['evidence']['prompt']
            assert 'filter 和 sort' in second['review']['prompt']
            exported = Path(qa.ok('export_delivery', {'id':key, 'outDir':str(qa.project.parent)}))
            md = exported.read_text(encoding='utf8')
            assert '复用 alpha 第 1 轮' in md and '成员问答' in md and PROVIDER_KEY not in md
            page.evaluate("rid => location.hash = '#/?run=' + rid", key)
            page.reload(wait_until='domcontentloaded')
            page.locator('.room-evidence .desk-carry').wait_for()
            assert '筛选参数如何传递' in page.locator('.room-evidence').inner_text()
            page.screenshot(path=str(out/'collaboration.png'))
    print('PASS: targeted rework, consultation, evidence levels, critical decisions, export and history')
    print('PASS: failed verification skipped review; rework retained the targeted decision and passed')
    print('PASS: cooperative stop kept active worker evidence; no downstream calls')
    print('PASS: queued stop, confirmation, guided stop, no worker invocation')
    print('PASS: desktop dispatch, 3 offline CLI doubles, gates, receipts, test, review, history and follow-up draft')


def main():
    exe, out = (Path(arg).resolve() for arg in sys.argv[1:3])
    assert exe.is_file()
    out.mkdir(parents=True,exist_ok=True)
    qa = Qa(exe,False)
    bin_dir = qa.root/'offline-tools'
    bin_dir.mkdir(parents=True)
    try:
        subprocess.run(['rustc','--edition=2021',str(HERE/'fixtures/workbench_cli.rs'),'-o',str(bin_dir/'claude.exe')],check=True,cwd=bin_dir)
        for tool in ('codex','kimi'):
            shutil.copyfile(bin_dir/'claude.exe',bin_dir/(tool+'.exe'))
        os.environ['PATH']=str(bin_dir)+os.pathsep+os.environ['PATH']
        for tool in ('claude','codex','kimi'):
            resolved = subprocess.check_output(['where.exe',tool],text=True).splitlines()[0]
            if not Path(resolved).samefile(bin_dir/(tool+'.exe')):
                raise RuntimeError('Refusing to run an installed CLI')
        qa.setup()
        exercise(qa,out)
    finally:
        qa.teardown()


if __name__ == '__main__':
    main()
