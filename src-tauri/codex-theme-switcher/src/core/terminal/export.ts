import fs from "node:fs/promises";
import path from "node:path";
import { terminalArtPath } from "../themes.js";
import type { ThemePack } from "../types.js";
import { writeItermProfile } from "./iterm2.js";
import type { CliDescriptor, TerminalApplyResult } from "./types.js";
import { deriveProfileGuid, schemeNameFor } from "./windows-terminal.js";

/**
 * Export a theme's terminal assets (Windows Terminal snippet, iTerm2 dynamic
 * profile, character art, README) into a user-chosen directory, without
 * touching any live terminal configuration.
 */
export async function exportTerminalTheme(theme: ThemePack, cli: CliDescriptor, exportDir: string): Promise<TerminalApplyResult> {
  const scheme = theme.manifest.terminal?.scheme;
  if (!scheme) throw new Error(`Theme "${theme.id}" has no terminal scheme.`);

  const dir = path.resolve(exportDir);
  await fs.mkdir(dir, { recursive: true });

  const { name: _ignored, ...colors } = scheme;
  const wtSnippet = {
    scheme: { name: schemeNameFor(theme.id), ...colors },
    profile: {
      guid: deriveProfileGuid(theme.id, cli.id),
      name: `${cli.displayName} · ${theme.manifest.name}`,
      commandline: cli.commandPath ?? cli.command,
      colorScheme: schemeNameFor(theme.id),
      useAcrylic: false,
      historySize: 1000,
      ...(terminalArtPath(theme)
        ? {
            backgroundImage: "<absolute path to art.png>",
            backgroundImageOpacity: Math.min(0.2, Math.max(0.1, theme.manifest.terminal?.backgroundImageOpacity ?? 0.15)),
            backgroundImageAlignment: "bottomRight",
            backgroundImageStretchMode: "uniformToFill",
          }
        : {}),
    },
  };
  await fs.writeFile(path.join(dir, `windows-terminal-${theme.id}.json`), JSON.stringify(wtSnippet, null, 2), "utf8");

  await writeItermProfile(theme, cli, dir);

  const art = terminalArtPath(theme);
  if (art) {
    await fs.copyFile(art, path.join(dir, "art.png"));
  }

  const readme = [
    `# ${theme.manifest.name} — terminal skin for ${cli.displayName}`,
    "",
    `- \`windows-terminal-${theme.id}.json\`: merge \`scheme\` into Windows Terminal settings.json \`schemes\`,`,
    "  and \`profile\` into `profiles.list`. Fill in the absolute art path if you use the background image.",
    `- \`autoflows-${cli.id}-${theme.id}.iterm2.json\`: iTerm2 Dynamic Profile (untested, generated on Windows).`,
    art ? "- `art.png`: background image referenced by both profiles." : null,
    "",
    "Opacity is clamped to [0.10, 0.20] and acrylic is disabled to keep text readable.",
  ].filter((line): line is string => line !== null);
  await fs.writeFile(path.join(dir, "README.md"), readme.join("\n"), "utf8");

  return { ok: true, adapter: "export", themeId: theme.id, exportDir: dir };
}
