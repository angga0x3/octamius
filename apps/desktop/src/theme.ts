/** Terminal palettes. These only change the terminal surface, not the app
 * chrome: the chrome is the product's identity, the terminal theme belongs to
 * the user's taste. */
export interface Theme {
  label: string;
  bg: string;
  fg: string;
  green: string;
  blue: string;
  yellow: string;
  red: string;
  magenta: string;
  cyan: string;
  dim: string;
}

export const THEMES: Record<string, Theme> = {
  Ink: {
    label: "Ink",
    bg: "#0c0d0b",
    fg: "#e4e0d3",
    green: "#b5e853",
    blue: "#7cc7ff",
    yellow: "#ffc95c",
    red: "#ff6b4a",
    magenta: "#d6a2ff",
    cyan: "#5ee0d4",
    dim: "#8b897c",
  },
  Paper: {
    label: "Paper",
    bg: "#f1ede1",
    fg: "#26241f",
    green: "#3f6a0b",
    blue: "#1c569c",
    yellow: "#7a5200",
    red: "#a9350a",
    magenta: "#79279f",
    cyan: "#0b6b67",
    dim: "#6b6759",
  },
  "Tokyo Night": {
    label: "Tokyo Night",
    bg: "#1a1b26",
    fg: "#c0caf5",
    green: "#9ece6a",
    blue: "#7aa2f7",
    yellow: "#e0af68",
    red: "#f7768e",
    magenta: "#bb9af7",
    cyan: "#7dcfff",
    dim: "#8b93b8",
  },
  Gruvbox: {
    label: "Gruvbox",
    bg: "#282828",
    fg: "#ebdbb2",
    green: "#b8bb26",
    blue: "#83a598",
    yellow: "#fabd2f",
    red: "#fb4934",
    magenta: "#d3869b",
    cyan: "#8ec07c",
    dim: "#a89984",
  },
};

export const ACCENTS: Record<string, { label: string; color: string; ink: string }> = {
  lime: { label: "Sinyal", color: "#d4ff3a", ink: "#141800" },
  flare: { label: "Suar", color: "#ff6a2b", ink: "#1a0700" },
  cyan: { label: "Es", color: "#5ee0ff", ink: "#00161d" },
  violet: { label: "Ungu", color: "#c3abff", ink: "#140a2c" },
  bone: { label: "Tulang", color: "#ece8dc", ink: "#111111" },
};

export function applyTheme(name: string): void {
  const theme = THEMES[name] ?? THEMES.Ink!;
  const root = document.documentElement.style;
  root.setProperty("--term-bg", theme.bg);
  root.setProperty("--term-fg", theme.fg);
  root.setProperty("--term-green", theme.green);
  root.setProperty("--term-blue", theme.blue);
  root.setProperty("--term-yellow", theme.yellow);
  root.setProperty("--term-red", theme.red);
  root.setProperty("--term-magenta", theme.magenta);
  root.setProperty("--term-cyan", theme.cyan);
  root.setProperty("--term-dim", theme.dim);
}

export function applyAccent(name: string): void {
  const accent = ACCENTS[name] ?? ACCENTS.lime!;
  const root = document.documentElement.style;
  root.setProperty("--acc", accent.color);
  root.setProperty("--acc-ink", accent.ink);
}