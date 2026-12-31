import { useLayoutEffect, useRef, useState } from "react";
import { Gamepad2, Headphones, Keyboard, Mouse, Pencil, RefreshCw, Bell, Plus, Minus, Zap } from "lucide-react";
import { motion } from "motion/react";
import type { Device, Panel, Send } from "../bridge";
import { Switch } from "./ui/switch";

const icons = { mouse: Mouse, keyboard: Keyboard, gamepad: Gamepad2, headphones: Headphones };
const time = new Intl.DateTimeFormat("en-GB", { hour: "2-digit", minute: "2-digit", hourCycle: "h23" });

type Content = { snapshot: Panel["snapshot"]; send: Send };

function DeviceIcon({ device, compact = false }: { device: Device; compact?: boolean }) {
  const Icon = icons[device.kind];
  return <Icon className="device-icon" aria-hidden size={compact ? 20 : 24}
    strokeWidth={compact ? 1.8 : 1.55} />;
}

function Refresh({ device: d, send }: { device: Device; send: Send }) {
  if (!d.canRefresh && !d.refreshing) return null;
  return (
    <button className="icon-btn refresh" title={"Refresh " + d.name} disabled={d.refreshing}
      onClick={() => send({ type: "refresh", id: d.id })}>
      <RefreshCw size={16} strokeWidth={1.65} className={d.refreshing ? "animate-spin" : ""} />
    </button>
  );
}

function Reading({ device: d, send }: { device: Device; send: Send }) {
  return (
    <li className="reading">
      <DeviceIcon device={d} />
      <div className="min-w-0">
        <div className="flex items-center device-title">
          <h2 className="truncate" title={d.name}>{d.name}</h2>
          <Refresh device={d} send={send} />
          <span className="level ml-auto pl-2 tabular-nums">{d.charging && <Zap size={15} fill="currentColor" aria-hidden />}{d.label}</span>
        </div>
        <div className="track" role="meter" aria-label={d.name + " battery"}
          aria-valuemin={0} aria-valuemax={100} aria-valuenow={d.percent ?? undefined} aria-valuetext={d.label}>
          <motion.div data-tone={d.tone} initial={false}
            animate={{ width: (d.percent ?? 0) + "%" }} transition={{ duration: 0.18 }} />
        </div>
        <p className="description" data-charging={d.charging}>
          {d.transport} · {d.status}
          {d.updated !== null && <> · Updated {time.format(d.updated)}</>}
        </p>
      </div>
    </li>
  );
}

export function Readings({ snapshot, send }: Content) {
  const connected = snapshot.devices.filter(d => !d.removed && d.connected);
  const pending = snapshot.devices.filter(d => !d.removed && d.pending);
  return (
    <div className="readings">
      {connected.length > 0 && <ul>
        {connected.map(d => <Reading key={d.id} device={d} send={send} />)}
      </ul>}
      {!connected.length && !pending.length && <p className="empty">No connected devices</p>}
      {pending.map(d =>
        <div key={d.id} className="pending">
          <DeviceIcon device={d} />
          <div className="min-w-0">
            <div className="flex items-center justify-between gap-2">
              <h2 className="truncate" title={d.name}>{d.name}</h2>
              <strong>{d.label}</strong>
            </div>
            <p className="description">{d.transport} · {d.refreshing ? "Checking…" : d.status}</p>
          </div>
          <Refresh device={d} send={send} />
        </div>
      )}
    </div>
  );
}

function Toggle({ title, name = "", value, change }: {
  title: string; name?: string; value: boolean; change: (value: boolean) => void;
}) {
  return (
    <label className="toggle">
      {title}
      <Switch aria-label={(title + " " + name).trim()} checked={value} onCheckedChange={change} />
    </label>
  );
}

function Rename({ device, close, send }: { device: Device; close: () => void; send: Send }) {
  const input = useRef<HTMLInputElement>(null);
  const done = useRef(false);
  useLayoutEffect(() => {
    input.current?.focus();
    input.current?.select();
    input.current?.scrollIntoView({ block: "nearest" });
  }, []);
  const finish = (save: boolean) => {
    if (done.current) return;
    done.current = true;
    const value = input.current?.value.trim() ?? "";
    if (save && value !== device.name) send({ type: "rename", id: device.id, name: value });
    close();
  };
  return <input ref={input} aria-label="Device name" maxLength={64} defaultValue={device.name}
    placeholder={device.original} onBlur={() => finish(true)}
    onKeyDown={e => {
      if (e.nativeEvent.isComposing) return;
      if (e.key === "Escape" || e.key === "Enter") {
        e.stopPropagation();
        e.preventDefault();
        finish(e.key === "Enter");
      }
    }} />;
}

export function Settings({ snapshot, send, rename }: Content & { rename: string | null }) {
  const [editing, edit] = useState(rename);
  const [adding, setAdding] = useState(false);
  const active = snapshot.devices.filter(d => !d.removed);
  const available = snapshot.devices.filter(d => d.removed);
  const [low, critical] = snapshot.thresholds;
  return (
    <div className="preferences">
      <section>
        <div className="device-heading">
          <h2>Devices</h2>
          <button aria-expanded={adding} onClick={() => {
            if (!adding) send({ type: "scan" });
            setAdding(!adding);
          }}>{adding ? "Done" : <><Plus size={15} />Add device</>}</button>
        </div>
        {adding && <div className="picker">
          <p>Pair a Bluetooth device in Windows or plug in a supported USB receiver. New devices appear automatically.</p>
          {available.map(d => <button key={d.id} title={"Add " + d.name}
            onClick={() => send({ type: "removed", id: d.id, value: false })}>
            <Plus size={16} /><span className="truncate">{d.name}</span><small>{d.transport}</small>
          </button>)}
        </div>}
        {!active.length && !adding && <p className="empty">No devices selected</p>}
        <ul>
          {active.map(d =>
            <li key={d.id}>
              <div className="device-heading-row">
                <DeviceIcon device={d} compact />
                {editing === d.id
                  ? <Rename device={d} send={send} close={() => edit(null)} />
                  : <>
                      <h3 title={d.name} className="truncate">{d.name}</h3>
                      <button className="icon-btn" title={"Rename " + d.name} onClick={() => edit(d.id)}>
                        <Pencil size={16} strokeWidth={1.65} />
                      </button>
                      <button className="icon-btn remove" title={"Remove " + d.name}
                        onClick={() => send({ type: "removed", id: d.id, value: true })}>
                        <Minus size={17} />
                      </button>
                    </>}
              </div>
              <div className="description device-state flex items-center">
                {d.blocked ? "Receiver recovery unconfirmed. Polling stopped." : d.transport + " · " + d.status}
                {!d.connected && !snapshot.demo && <Refresh device={d} send={send} />}
              </div>
              <div className="device-toggles">
                <Toggle title="Taskbar" name={d.name} value={d.taskbar}
                  change={value => send({ type: "taskbar", id: d.id, value })} />
                <Toggle title="Alerts" name={d.name} value={d.alerts}
                  change={value => send({ type: "alerts", id: d.id, value })} />
              </div>
            </li>
          )}
        </ul>
        <div className="thresholds">
          <p>Low battery alerts at {low}% and {critical}%</p>
          {!snapshot.demo && <button className="icon-btn" title="Test notification"
            onClick={() => send({ type: "testNotification" })}><Bell size={16} /></button>}
        </div>
      </section>
      <section className="general">
        <h2>General</h2>
        <Toggle title="Start with Windows" value={snapshot.general.startup}
          change={value => send({ type: "startup", value })} />
        <Toggle title="Diagnostic logging" value={snapshot.general.logging}
          change={value => send({ type: "logging", value })} />
      </section>
    </div>
  );
}
