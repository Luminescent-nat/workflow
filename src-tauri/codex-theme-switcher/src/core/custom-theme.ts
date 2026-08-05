import { execFile } from "node:child_process";
import fs from "node:fs/promises";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { promisify } from "node:util";
import { userThemesRoot } from "./themes.js";

const execFileAsync = promisify(execFile);
const __dirname = path.dirname(fileURLToPath(import.meta.url));

function switcherRoot(): string {
  // dist/core/custom-theme.js -> ../.. (switcher root)
  return path.resolve(__dirname, "..", "..");
}

async function palettePython(): Promise<string> {
  // Prefer the bundled artgen venv (has PIL); fall back to system python.
  const venv = path.join(switcherRoot(), "themes", ".artgen", "venv", "Scripts", "python.exe");
  try {
    await fs.access(venv);
    return venv;
  } catch {
    return "python";
  }
}

export interface CreateCustomThemeOptions {
  name: string;
  imagePath: string;
  accent?: string;
  id?: string;
}

function slugify(input: string): string {
  const slug = input
    .toLowerCase()
    .replace(/[^a-z0-9一-鿿]+/g, "-")
    .replace(/^-+|-+$/g, "")
    .slice(0, 40);
  return slug || `theme-${Date.now()}`;
}

/** Create a user theme from an image. Returns the created theme meta. */
export async function createCustomTheme(options: CreateCustomThemeOptions): Promise<Record<string, unknown>> {
  const id = options.id ?? `custom-${slugify(options.name)}`;
  const dir = path.join(userThemesRoot(), id);
  await fs.mkdir(dir, { recursive: true });

  const script = path.join(switcherRoot(), "scripts", "derive-palette.py");
  const args = [
    script,
    options.imagePath,
    "--out-image",
    path.join(dir, "art.png"),
    "--css-out",
    dir,
    "--css-id",
    id,
    "--label",
    options.name,
  ];
  if (options.accent) args.push("--accent", options.accent);

  let stdout: string;
  try {
    const result = await execFileAsync(await palettePython(), args, { timeout: 60000 });
    stdout = result.stdout;
  } catch (error) {
    throw new Error(`图片取色失败：${(error as Error).message}`);
  }

  const palette = JSON.parse(stdout.trim().split("\n").pop()!) as {
    accent: string;
    surface: string;
    ink: string;
    terminal: Record<string, unknown>;
  };

  const manifest = {
    id,
    name: options.name,
    description: "自定义主题（图片导入）",
    author: "user",
    version: "1.0.0",
    preview: { accent: palette.accent, surface: palette.surface, ink: palette.ink },
    desktop: {
      appearanceTheme: "light",
      appearanceLightChromeTheme: {
        accent: palette.accent,
        ink: palette.ink,
        surface: palette.surface,
      },
    },
    terminal: palette.terminal,
  };
  await fs.writeFile(path.join(dir, "theme.json"), JSON.stringify(manifest, null, 2) + "\n", "utf8");

  return {
    ok: true,
    id,
    name: options.name,
    dir,
    preview: manifest.preview,
    terminal: Boolean(palette.terminal?.scheme),
  };
}

/** Delete a user theme. Builtin themes cannot be deleted. */
export async function deleteCustomTheme(id: string): Promise<Record<string, unknown>> {
  if (!id.startsWith("custom-")) {
    throw new Error(`主题 "${id}" 是内置主题，不能删除。`);
  }
  const dir = path.join(userThemesRoot(), id);
  try {
    await fs.access(path.join(dir, "theme.json"));
  } catch {
    throw new Error(`自定义主题 "${id}" 不存在。`);
  }
  await fs.rm(dir, { recursive: true, force: true });
  return { ok: true, deleted: id };
}
