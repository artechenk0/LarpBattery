export interface Device {
  id: string;
  name: string;
  alias: string;
  original: string;
  kind: "mouse" | "headphones" | "keyboard" | "gamepad";
  transport: string;
  status: string;
  connected: boolean;
  pending: boolean;
  label: string;
  percent: number | null;
  tone: "low" | "critical" | "accent";
  updated: number | null;
  taskbar: boolean;
  removed: boolean;
  charging: boolean;
  alerts: boolean;
  canRefresh: boolean;
  refreshing: boolean;
  blocked: boolean;
}

export interface Demo {
  paused: boolean;
  step: number;
  total: number;
  title: string;
  remaining: number;
}

export interface Panel {
  snapshot: {
    devices: Device[];
    general: { startup: boolean; logging: boolean };
    demo: Demo | null;
    notice: { title: string; message: string } | null;
    thresholds: [number, number];
  };
  navigation: { serial: number; settings: boolean; rename: string | null };
  light: boolean;
  transparency: boolean;
}

export type Command =
  | { type: "rename"; id: string; name: string }
  | { type: "taskbar" | "removed" | "alerts"; id: string; value: boolean }
  | { type: "startup" | "logging"; value: boolean }
  | { type: "refresh"; id: string }
  | { type: "demo"; action: "pause" | "resume" | "previous" | "next" | "restart" }
  | { type: "scan" | "dismissNotice" | "testNotification" };

export type Send = (command: Command) => void;

declare global {
  interface Window {
    __TAURI__: {
      core: { invoke<T>(name: string, args?: Record<string, unknown>): Promise<T> };
    };
  }
}

export const panel = () => window.__TAURI__.core.invoke<Panel>("panel");
export const submit = (command: Command) =>
  window.__TAURI__.core.invoke<Panel>("submit", { command });
export const dismiss = () => window.__TAURI__.core.invoke<void>("dismiss");
export const fit = (height: number) => window.__TAURI__.core.invoke<void>("fit", { height });
export const painted = () => window.__TAURI__.core.invoke<void>("painted");
