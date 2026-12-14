import { packageApp } from "@crabnebula/packager";
import { mkdir, mkdtemp, readFile, readdir, rename } from "node:fs/promises";
import { createHash } from "node:crypto";
import { resolve } from "node:path";

if (process.platform !== "win32" || process.arch !== "x64") {
  throw new Error("Windows x64 packaging requires Windows x64 Node.js.");
}

const config = JSON.parse(await readFile("src-tauri/tauri.conf.json", "utf8"));
const pkg = JSON.parse(await readFile("package.json", "utf8"));
if (config.version !== pkg.version) throw new Error("Version mismatch between Tauri and npm");
const binariesDir = resolve("src-tauri", process.env.CARGO_TARGET_DIR || "target", "release");
const releaseDir = resolve(binariesDir, "packager", config.version);
await mkdir(releaseDir, { recursive: true });
// Never publish an installer left over from a different attempt.
const outDir = await mkdtemp(resolve(releaseDir, "build-"));
const binary = await readFile(resolve(binariesDir, `${pkg.name}.exe`));
if (binary.readUInt16LE(binary.readUInt32LE(0x3c) + 4) !== 0x8664) {
  throw new Error("Expected an x64 Windows executable");
}

await packageApp({
  productName: config.productName,
  identifier: config.identifier,
  version: config.version,
  description: "Auto flows - Multi-CLI workspace",
  homepage: "https://github.com/Luminescent-nat/workflow",
  binaries: [{ path: pkg.name, main: true }],
  binariesDir,
  outDir,
  formats: ["nsis"],
  icons: ["src-tauri/icons/icon.ico"],
  nsis: {
    installerIcon: "src-tauri/icons/icon.ico",
    installMode: "currentUser",
    languages: ["English", "SimpChinese", "TradChinese", "Japanese"],
  },
});

const name = `Auto-flows-${config.version}-x64-setup.exe`;
const installers = (await readdir(outDir)).filter((f) => f.endsWith(".exe"));
if (installers.length !== 1) throw new Error(`Check Packager output: ${outDir}`);
const setup = resolve(releaseDir, name);
await rename(resolve(outDir, installers[0]), setup);
console.log(setup);
console.log("SHA-256:", createHash("sha256").update(await readFile(setup)).digest("hex"));
