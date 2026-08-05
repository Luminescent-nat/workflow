import { buildGenericPayload, buildPayload, CdpSession, waitForTargets } from "./core/injector.js";
import { readState, readTargetState } from "./core/state.js";
import { buildGenericCss, loadTheme } from "./core/themes.js";

function sleep(ms: number) {
  return new Promise<void>((resolve) => setTimeout(resolve, ms));
}

/** Watch the chatgpt-desktop renderer and re-inject the theme on navigation. */
export async function runDaemon(themeId: string, port: number, timeoutMs: number) {
  const theme = await loadTheme(themeId);
  const payload = buildPayload(theme);
  const sessions = new Map<string, CdpSession>();
  const registrationDeadline = Date.now() + 5000;
  let stopping = false;
  const stop = () => {
    stopping = true;
  };
  process.on("SIGINT", stop);
  process.on("SIGTERM", stop);

  console.error(`[codex-theme daemon] watching theme ${themeId} on port ${port}`);

  while (Date.now() < registrationDeadline) {
    const state = await readState();
    if (state?.themeId === themeId && state.injectorPid === process.pid) break;
    await sleep(100);
  }

  const registeredState = await readState();
  if (registeredState?.themeId !== themeId || registeredState.injectorPid !== process.pid) return;

  while (!stopping) {
    const state = await readState();
    if (state?.themeId !== themeId || state.injectorPid !== process.pid) break;

    let targets: Awaited<ReturnType<typeof waitForTargets>> = [];
    try {
      targets = await waitForTargets(port, 1000);
    } catch {
      await sleep(1500);
      continue;
    }

    const activeIds = new Set(targets.map((t) => t.id));
    for (const [id, session] of sessions) {
      if (!activeIds.has(id) || session.closed) {
        session.close();
        sessions.delete(id);
      }
    }

    for (const target of targets) {
      if (sessions.has(target.id)) continue;
      try {
        const session = await new CdpSession(target).open();
        session.on("Page.loadEventFired", () => {
          setTimeout(() => {
            session.evaluate(payload).catch((error) => {
              console.error(`[codex-theme daemon] reinject failed: ${error.message}`);
            });
          }, 250);
        });
        await session.evaluate(payload);
        sessions.set(target.id, session);
        console.error(`[codex-theme daemon] injected target ${target.id}`);
      } catch (error) {
        console.error(`[codex-theme daemon] inject failed for ${target.id}: ${(error as Error).message}`);
      }
    }
    await sleep(2000);
  }

  for (const session of sessions.values()) session.close();
}

/** Watch a generic Electron target (kimi-work, workbuddy, ...) and re-inject on navigation. */
export async function runGenericDaemon(themeId: string, targetId: string, port: number) {
  const theme = await loadTheme(themeId);
  const { resolveTarget } = await import("./core/targets/index.js");
  const extraCss = resolveTarget(targetId)?.extraCss?.(theme) ?? "";
  const payload = buildGenericPayload(theme, buildGenericCss(theme) + extraCss);
  const sessions = new Map<string, CdpSession>();
  let stopping = false;
  const stop = () => {
    stopping = true;
  };
  process.on("SIGINT", stop);
  process.on("SIGTERM", stop);

  console.error(`[codex-theme daemon] watching ${targetId} theme ${themeId} on port ${port}`);

  while (!stopping) {
    const state = await readTargetState(targetId);
    if (state?.themeId !== themeId || state.injectorPid !== process.pid) break;

    let targets: Awaited<ReturnType<typeof waitForTargets>> = [];
    try {
      targets = await waitForTargets(port, 1000, "");
    } catch {
      await sleep(1500);
      continue;
    }

    const activeIds = new Set(targets.map((t) => t.id));
    for (const [id, session] of sessions) {
      if (!activeIds.has(id) || session.closed) {
        session.close();
        sessions.delete(id);
      }
    }

    for (const target of targets) {
      if (sessions.has(target.id)) continue;
      try {
        const session = await new CdpSession(target).open();
        session.on("Page.loadEventFired", () => {
          setTimeout(() => {
            session.evaluate(payload).catch((error) => {
              console.error(`[codex-theme daemon] reinject failed: ${error.message}`);
            });
          }, 250);
        });
        await session.evaluate(payload);
        sessions.set(target.id, session);
        console.error(`[codex-theme daemon] injected target ${target.id}`);
      } catch (error) {
        console.error(`[codex-theme daemon] inject failed for ${target.id}: ${(error as Error).message}`);
      }
    }
    await sleep(2000);
  }

  for (const session of sessions.values()) session.close();
}
