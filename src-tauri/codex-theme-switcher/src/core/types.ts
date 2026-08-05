export interface TerminalColorScheme {
  name?: string;
  background: string;
  foreground: string;
  cursorColor: string;
  selectionBackground: string;
  black: string;
  red: string;
  green: string;
  yellow: string;
  blue: string;
  purple: string;
  cyan: string;
  white: string;
  brightBlack: string;
  brightRed: string;
  brightGreen: string;
  brightYellow: string;
  brightBlue: string;
  brightPurple: string;
  brightCyan: string;
  brightWhite: string;
}

export interface TerminalThemeSection {
  scheme: TerminalColorScheme;
  /** Relative to the theme pack directory (e.g. "art.png"). */
  backgroundImage?: string;
  backgroundImageOpacity?: number;
  backgroundImageAlignment?: string;
}

export interface ThemeManifest {
  id: string;
  name: string;
  description?: string;
  author?: string;
  version?: string;
  preview?: {
    accent: string;
    surface: string;
    ink: string;
  };
  /** Terminal (CLI) profile colors for Windows Terminal / iTerm2 targets. */
  terminal?: TerminalThemeSection;
  /** Override values written to [desktop] in ~/.codex/config.toml */
  desktop?: {
    appearanceTheme?: string;
    appearanceLightCodeThemeId?: string;
    appearanceLightChromeTheme?: {
      accent?: string;
      contrast?: number;
      fonts?: { code?: string; ui?: string };
      ink?: string;
      opaqueWindows?: boolean;
      semanticColors?: { diffAdded?: string; diffRemoved?: string; skill?: string };
      surface?: string;
    };
  };
}

export interface ThemePack {
  id: string;
  dir: string;
  manifest: ThemeManifest;
  css?: string;
  injectJs?: string;
  artBase64?: string;
  artMime?: string;
}

export interface InjectorOptions {
  port: number;
  timeoutMs: number;
}

export interface ApplyOptions extends InjectorOptions {
  restartExisting?: boolean;
  profilePath?: string;
  watch?: boolean;
}

export interface ThemeState {
  themeId: string;
  port: number;
  injectorPid?: number;
  startedAt: string;
  profilePath?: string;
}

export interface VerifyResult {
  pass: boolean;
  installed: boolean;
  version: string | null;
  stylePresent: boolean;
  chromePresent: boolean;
  chromePointerEvents: string;
  homePresent: boolean;
  suggestionsPresent: boolean;
  hero: Box | null;
  cards: Box[];
  composer: Box | null;
  sidebar: Box | null;
  viewport: { width: number; height: number };
  documentOverflow: { x: boolean; y: boolean };
}

export interface Box {
  x: number;
  y: number;
  width: number;
  height: number;
}

export interface CdpTarget {
  id: string;
  title: string;
  url: string;
  type: string;
  webSocketDebuggerUrl: string;
}

export type TargetKind = "desktop" | "cli";

export interface TargetStatus {
  id: string;
  kind: TargetKind;
  displayName: string;
  installed: boolean;
  detail?: string;
  currentTheme?: string;
}

export interface TargetApplyOptions {
  exportDir?: string;
  restartIfNeeded?: boolean;
  restartExisting?: boolean;
  profilePath?: string;
  port?: number;
  timeoutMs?: number;
}

export interface SkinTarget {
  id: string;
  kind: TargetKind;
  displayName: string;
  /** CDP debug port used when launching desktop targets (needed for skin launchers). */
  debugPort?: number;
  detect(): Promise<TargetStatus>;
  apply(theme: ThemePack, options?: TargetApplyOptions): Promise<unknown>;
  remove(): Promise<unknown>;
  verify?(): Promise<unknown>;
  /** Target-specific CSS layered on the generic skin (desktop targets with opaque root containers). */
  extraCss?: (theme: ThemePack) => string;
}
