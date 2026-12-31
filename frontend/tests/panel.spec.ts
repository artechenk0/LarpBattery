import { test, expect, type Page } from "@playwright/test";
import { spawn } from "node:child_process";
import { createInterface } from "node:readline";
import { resolve } from "node:path";
import type { Command, Panel } from "../src/bridge";

// Simulate the native window boundary only. The Rust executable owns the
// demo, clock, command validation, presentation rules and alert decisions.
async function open(page: Page, options: { liveLayout?: boolean; receiver?: boolean; desktop?: boolean; count?: number; rename?: string } = {}) {
  const driver = spawn(resolve("../target/debug/examples/demo-driver" + (process.platform === "win32" ? ".exe" : "")),
    options.desktop ? ["desktop"] : options.receiver ? ["receiver"] : options.liveLayout || options.count ? [String(options.count ?? 0)] : [],
    { stdio: ["pipe", "pipe", "inherit"] });
  page.on("close", () => { driver.stdin.end(); driver.kill(); });
  const queued: ((value: Panel["snapshot"]) => void)[] = [];
  createInterface({ input: driver.stdout }).on("line", line => queued.shift()?.(JSON.parse(line)));
  const errors: string[] = [];
  page.on("pageerror", e => errors.push(e.message));
  page.on("console", e => { if (e.type() === "error") errors.push(e.text()); });
  const state = { light: false, transparent: !!options.desktop, dismissed: false, advance: 0, painted: 0, errors };
  const nav = { settings: !!options.rename, serial: 1, rename: options.rename ?? null };
  await page.route("http://batteryshow.test/**", route => {
    const path = new URL(route.request().url()).pathname;
    if (path === "/favicon.ico") return route.fulfill({ status: 204 });
    if (path !== "/" && !/^\/assets\/[\w.-]+$/.test(path)) return route.abort();
    return route.fulfill({ path: resolve("dist", path === "/" ? "index.html" : path.slice(1)) });
  });
  await page.exposeFunction("nativeInvoke", async (name: string, args?: { command?: Command; height?: number }) => {
    if (name === "dismiss") { state.dismissed = true; return; }
    if (name === "painted") { state.painted++; return; }
    if (name === "fit") {
      const current = page.viewportSize()!;
      await page.setViewportSize({ width: current.width, height: Math.min(args!.height!, 560) });
      return;
    }
    if (name !== "submit" && name !== "panel") throw Error("Unexpected native command " + name);
    const snapshot = await new Promise<Panel["snapshot"]>(done => {
      queued.push(done);
      driver.stdin.write(JSON.stringify({ advance: state.advance, command: args?.command }) + "\n");
      state.advance = 0;
    });
    return { snapshot, navigation: nav, light: state.light, transparency: state.transparent };
  });
  await page.addInitScript(() => {
    window.__TAURI__ = { core: { invoke: (window as any).nativeInvoke } };
  });
  await page.goto("/");
  await expect(page.getByRole("heading", { level: 1 })).toBeVisible();
  await expect.poll(() => state.painted).toBe(1);
  return state;
}

async function capture(page: Page, name: string) {
  await page.mouse.move(1, 1);
  await page.waitForFunction(() => Number(getComputedStyle(document.querySelector(".frame")!).opacity) === 1);
  await page.waitForTimeout(210);
  await page.locator(".frame").screenshot({ path: "test-results/" + name + ".png" });
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)).toBe(true);
}

test.describe("three devices at 125% scale", () => {
  test.use({ deviceScaleFactor: 1.25 });
  test("compact vectors, clean background and a complete Settings page", async ({ page }) => {
    const state = await open(page, { desktop: true });
    await expect(page.getByText("96%")).toBeVisible();
    await expect(page.getByText("~55%")).toBeVisible();
    await expect(page.locator(".reading .device-icon").first()).toHaveCSS("width", "24px");
    const root = page.locator("#root");
    await expect(root).toHaveCSS("background-color", "rgba(40, 40, 40, 0.97)");
    await expect(root).toHaveCSS("backdrop-filter", "blur(28px)");
    await page.getByRole("button", { name: "Settings" }).click();
    await expect(page.getByRole("switch")).toHaveCount(8);
    await expect(page.getByRole("switch", { name: "Taskbar G435 Bluetooth Gaming Headset" })).not.toBeChecked();
    await expect(page.getByRole("switch", { name: "Diagnostic logging" })).toBeInViewport({ ratio: 1 });
    await expect.poll(() => page.locator(".scroll").evaluate(e => e.scrollHeight - e.clientHeight)).toBe(0);
    await expect(root).toHaveCSS("transform", "none");
    for (const icon of await page.locator(".preferences .device-icon").all()) {
      await expect(icon).toHaveCSS("width", "20px");
      await expect(icon).toHaveCSS("height", "20px");
    }
    await capture(page, "settings-125");
    await page.evaluate(() => {
      document.body.style.background = "linear-gradient(#fff 60%, #000 60%) fixed";
    });
    await capture(page, "settings-contrast");
    state.transparent = false;
    await expect(root).toHaveCSS("background-color", "rgb(41, 41, 41)");
    await expect(root).toHaveCSS("backdrop-filter", "none");
    state.light = true;
    await expect(root).toHaveCSS("background-color", "rgb(249, 249, 249)");
    await capture(page, "settings-125-light");
    await page.getByTitle("Back").click();
    await expect(page.getByRole("button", { name: "Settings" })).toBeInViewport({ ratio: 1 });
    expect(state.errors).toEqual([]);
  });
});

test("receiver alone, explicit G435 reading, offline retry and recovery lock", async ({ page }) => {
  const state = await open(page, { receiver: true });
  const refresh = page.getByTitle("Refresh Logitech G435");
  await expect(page.getByText(/Link unconfirmed/)).toBeVisible();
  await expect(page.getByText("—")).toBeVisible();
  await expect(page.getByRole("meter")).toHaveCount(0);
  await refresh.click();
  await expect(page.getByText("~41%")).toBeVisible();
  await expect(page.getByRole("meter")).toHaveAttribute("aria-valuenow", "41");
  await refresh.click();
  await expect(page.getByText("No connected devices")).toBeVisible();
  await page.getByRole("button", { name: "Settings" }).click();
  await expect(page.getByText("Disconnected")).toBeVisible();
  await refresh.click();
  await expect(page.getByText(/Polling stopped/)).toBeVisible();
  await expect(refresh).toHaveCount(0);
  expect(state.errors).toEqual([]);
});

test("production layout and two themes", async ({ page }) => {
  const state = await open(page, { liveLayout: true });
  await expect(page.getByText("87%")).toBeVisible();
  await expect(page.getByText("~18%")).toBeVisible();
  await capture(page, "flyout-dark");
  await page.getByRole("button", { name: "Settings" }).click();
  await expect(page.getByRole("switch")).toHaveCount(6);
  await expect(page.getByTitle("Test notification")).toBeVisible();
  await capture(page, "settings-dark");
  state.light = true;
  await expect(page.locator("html")).toHaveAttribute("data-theme", "light");
  await capture(page, "settings-light");
  await page.getByTitle("Test notification").click();
  await expect(page.getByRole("status")).toContainText("Test notification");
  await page.getByTitle("Dismiss").click();
  await page.getByTitle("Back").click();
  await capture(page, "flyout-light");
  expect(state.errors).toEqual([]);
});

test("rename, taskbar, alerts, general preferences, Esc and an incoming rename request", async ({ page }) => {
  const state = await open(page, { rename: "demo:g435" });
  const input = page.getByRole("textbox", { name: "Device name" });
  await expect(input).toBeFocused();
  await input.fill("Мои наушники");
  state.light = true;
  await expect(page.locator("html")).toHaveAttribute("data-theme", "light");
  await expect(input).toHaveValue("Мои наушники");
  await input.press("Enter");
  await expect(page.getByText("Мои наушники")).toBeVisible();
  const taskbar = page.getByRole("switch", { name: "Taskbar Мои наушники" });
  const alerts = page.getByRole("switch", { name: "Alerts Мои наушники" });
  await taskbar.click();
  await expect(taskbar).not.toBeChecked();
  await expect(alerts).toBeChecked();
  await alerts.click();
  await expect(alerts).not.toBeChecked();
  for (const name of ["Start with Windows", "Diagnostic logging"]) {
    const control = page.getByRole("switch", { name });
    await control.click();
    await expect(control).not.toBeChecked();
  }
  await expect(page.getByTitle("Test notification")).toHaveCount(0);
  await page.getByTitle("Rename Мои наушники").click();
  await input.fill("discard");
  await input.press("Escape");
  await expect(input).toHaveCount(0);
  expect(state.dismissed).toBe(false);
  await page.getByTitle("Back").click();
  await expect(page.getByText("Мои наушники")).toBeVisible();
  await page.keyboard.press("Escape");
  await expect.poll(() => state.dismissed).toBe(true);
  expect(state.errors).toEqual([]);
});

test("real virtual clock, alerts, controls and reconnect", async ({ page }) => {
  const state = await open(page);
  await capture(page, "demo");
  await expect(page.getByText("~41%")).toBeVisible();
  await page.getByTitle("Pause").click();
  await expect(page.getByTitle("Resume")).toBeVisible();
  state.advance = 60_000;
  await expect.poll(() => state.advance).toBe(0);
  await expect(page.getByText("87%")).toBeVisible();
  await page.getByTitle("Next stage").click();
  await expect(page.getByText("21%")).toBeVisible();
  await page.getByTitle("Previous stage").click();
  await expect(page.getByText("87%")).toBeVisible();
  await page.getByTitle("Resume").click();
  await expect(page.getByTitle("Pause")).toBeVisible();
  state.advance = 20_000;
  await expect(page.getByText("AJAZZ AJ159 Pro is at 9%.")).toBeVisible();
  await page.getByTitle("Dismiss").click();
  await expect(page.getByRole("status")).toHaveCount(0);
  await page.getByTitle("Refresh AJAZZ AJ159 Pro").click();
  await expect(page.getByRole("status")).toHaveCount(0);
  state.advance = 16_000;
  await expect(page.getByText("Mouse disconnected")).toBeVisible();
  await expect(page.getByText("AJAZZ AJ159 Pro", { exact: true })).toHaveCount(0);
  await page.getByTitle("Next stage").click();
  await expect(page.getByText("AJAZZ AJ159 Pro", { exact: true })).toBeVisible();
  await page.getByTitle("Next stage").click();
  await expect(page.getByText("Charging", { exact: true })).toBeVisible();
  await page.getByTitle("Restart").click();
  await expect(page.getByText("87%")).toBeVisible();
  expect(state.errors).toEqual([]);
});

test("long lists scroll without moving the header, footer or edit cursor", async ({ page }) => {
  const state = await open(page, { count: 15 });
  const scroll = page.locator(".scroll");
  await expect.poll(() => scroll.evaluate(e => e.scrollHeight > e.clientHeight)).toBe(true);
  await page.getByText("AJ159 duplicate 15").scrollIntoViewIfNeeded();
  await expect(page.getByRole("button", { name: "Settings" })).toBeInViewport();
  await page.getByRole("button", { name: "Settings" }).click();
  await page.getByTitle("Rename AJ159 duplicate 12", { exact: true }).click();
  await page.getByRole("textbox").fill("Keep this draft");
  const y = await scroll.evaluate(e => e.scrollTop);
  expect(y).toBeGreaterThan(0);
  state.light = true;
  await expect(page.locator("html")).toHaveAttribute("data-theme", "light");
  await expect(page.getByRole("textbox")).toHaveValue("Keep this draft");
  expect(await scroll.evaluate(e => e.scrollTop)).toBe(y);
  expect(state.errors).toEqual([]);
});

test("unknown charge, genuine zero, long names and independent switches", async ({ page }) => {
  const state = await open(page, { count: 2 });
  await expect(page.getByText("—")).toBeVisible();
  await expect(page.getByText("0%", { exact: true })).toBeVisible();
  await expect(page.getByText(/Charging · Updated/)).toBeVisible();
  await page.getByRole("button", { name: "Settings" }).click();
  const first = page.getByRole("switch", { name: "Taskbar AJ159 duplicate 1" });
  const second = page.getByRole("switch", { name: "Taskbar AJ159 duplicate 2" });
  await first.click();
  await expect(first).not.toBeChecked();
  await expect(second).toBeChecked();
  await page.getByTitle("Rename AJ159 duplicate 2").click();
  const longName = "Very long device name ".repeat(2) + " (work)";
  const input = page.getByRole("textbox");
  await input.fill(longName);
  await input.press("Enter");
  await expect(page.getByText(longName)).toBeVisible();
  await page.getByTitle("Back").click();
  await expect(page.getByText("AJ159 duplicate 1")).toHaveCount(1);
  expect(await page.locator(".scroll").evaluate(el => el.scrollWidth <= el.clientWidth)).toBe(true);
  await page.getByRole("button", { name: "Settings" }).click();
  await page.getByTitle("Rename " + longName).click();
  await input.fill("");
  await input.press("Tab");
  await expect(page.getByText("AJ159 duplicate 2")).toBeVisible();
  expect(state.errors).toEqual([]);
});

test("remove and restore a device with its preferences", async ({ page }) => {
  await open(page, { desktop: true });
  const name = "G435 Bluetooth Gaming Headset";
  await page.getByRole("button", { name: "Settings" }).click();
  await page.getByTitle("Remove " + name).click();
  const toggle = page.getByRole("switch", { name: "Taskbar " + name });
  await expect(toggle).toHaveCount(0);
  await page.getByTitle("Back").click();
  await expect(page.getByText(name, { exact: true })).toHaveCount(0);
  await page.getByRole("button", { name: "Settings" }).click();
  await page.getByRole("button", { name: "Add device" }).click();
  await page.getByTitle("Add " + name).click();
  await expect(toggle).toBeVisible();
  await expect(toggle).not.toBeChecked();
});
