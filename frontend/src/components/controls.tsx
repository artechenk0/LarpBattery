import { Pause, Play, RotateCcw, StepBack, StepForward, X } from "lucide-react";
import type { Demo, Send } from "../bridge";

export function DemoControls({ demo, send }: { demo: Demo; send: Send }) {
  return (
    <section className="demo" aria-label="Demo playback">
      <div>
        <span className="demo-tag">Demo</span>
        <span className="tabular-nums">{demo.step}/{demo.total} · {demo.remaining}s</span>
        <strong>{demo.title}</strong>
      </div>
      <div className="flex items-center">
        <button className="icon-btn" title="Previous stage" onClick={() => send({ type: "demo", action: "previous" })}>
          <StepBack size={17} />
        </button>
        <button className="icon-btn" title={demo.paused ? "Resume" : "Pause"}
          onClick={() => send({ type: "demo", action: demo.paused ? "resume" : "pause" })}>
          {demo.paused ? <Play size={17} /> : <Pause size={17} />}
        </button>
        <button className="icon-btn" title="Next stage" onClick={() => send({ type: "demo", action: "next" })}>
          <StepForward size={17} />
        </button>
        <button className="icon-btn" title="Restart" onClick={() => send({ type: "demo", action: "restart" })}>
          <RotateCcw size={16} />
        </button>
      </div>
    </section>
  );
}

export function Notice({ title, message, close }: { title: string; message: string; close: () => void }) {
  return (
    <div className="notice" role="status">
      <div className="min-w-0">
        <strong>{title}</strong>
        <p>{message}</p>
      </div>
      <button className="icon-btn" title="Dismiss" onClick={close}><X size={15} /></button>
    </div>
  );
}
