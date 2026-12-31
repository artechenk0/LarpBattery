import { useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";
import { createRoot } from "react-dom/client";
import { MotionConfig, motion } from "motion/react";
import { ArrowLeft, Settings as Gear } from "lucide-react";
import { dismiss, fit, painted, panel, submit, type Panel, type Send } from "./bridge";
import { DemoControls, Notice } from "./components/controls";
import { Readings, Settings } from "./components/devices";
import "./style.css";

function Screen({ data, send, report }: { data: Panel; send: Send; report: (error: unknown) => void }) {
  const { snapshot, navigation } = data;
  const [settings, showSettings] = useState(navigation.settings);
  const [rename, setRename] = useState(navigation.rename);
  const frame = useRef<HTMLDivElement>(null);
  const lastHeight = useRef(0);
  const mounted = useRef(false);
  const [ready, setReady] = useState(false);

  useLayoutEffect(() => {
    const node = frame.current;
    const scroller = node?.querySelector<HTMLElement>(".scroll");
    const content = scroller?.firstElementChild;
    if (!node || !scroller || !content) return;
    let active = true;
    const measure = () => {
      // Measure natural list height even when the OS clamps the window to the work area.
      const height = Math.ceil(node.getBoundingClientRect().height -
        scroller.getBoundingClientRect().height + content.getBoundingClientRect().height);
      if (height === lastHeight.current && mounted.current) return;
      lastHeight.current = height;
      fit(height).then(() => {
        if (!active || mounted.current) return;
        mounted.current = true;
        setReady(true);
        requestAnimationFrame(() => requestAnimationFrame(() => void painted().catch(report)));
      }).catch(report);
    };
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(node);
    observer.observe(content);
    for (const child of node.children) observer.observe(child);
    return () => { active = false; observer.disconnect(); };
  }, [settings, snapshot.notice !== null, report]);

  const goBack = () => { setRename(null); showSettings(false); };
  return (
    <motion.div className="frame" ref={frame} initial={{ y: 9, opacity: 0 }}
      animate={ready ? { y: 0, opacity: 1 } : { y: 9, opacity: 0 }} transition={{ duration: 0.16 }}>
      <header>
        {settings && <button className="icon-btn" title="Back" onClick={goBack}>
          <ArrowLeft size={20} strokeWidth={1.7} />
        </button>}
        <h1>{settings ? "Settings" : "BatteryShow"}</h1>
      </header>
      {snapshot.notice && <Notice {...snapshot.notice} close={() => send({ type: "dismissNotice" })} />}
      <div className="scroll" key={settings ? "settings" : "list"}>
        <motion.div initial={{ x: settings ? 12 : -8, opacity: 0 }}
          animate={{ x: 0, opacity: 1 }} transition={{ duration: 0.17, ease: "easeOut" }}>
          {settings
            ? <Settings snapshot={snapshot} send={send} rename={rename} />
            : <Readings snapshot={snapshot} send={send} />}
        </motion.div>
      </div>
      {snapshot.demo && <DemoControls demo={snapshot.demo} send={send} />}
      {!settings && <footer>
        <button onClick={() => showSettings(true)}><Gear size={20} strokeWidth={1.65} />
          <span>Settings</span>
        </button>
      </footer>}
    </motion.div>
  );
}

function App() {
  const [data, setData] = useState<Panel>();
  const [failed, setFailed] = useState("");
  const request = useRef(0);
  const report = useCallback((error: unknown) => setFailed(String(error)), []);
  const update = useCallback(async (result: Promise<Panel>) => {
    const ticket = ++request.current;
    try {
      const current = await result;
      if (ticket !== request.current) return;
      document.documentElement.dataset.theme = current.light ? "light" : "dark";
      document.documentElement.dataset.transparent = String(current.transparency);
      setData(current);
    } catch (error) {
      report(error);
    }
  }, [report]);

  useEffect(() => {
    // At most one background request and no timer outside a live WebView.
    let stopped = false;
    let timer: number | undefined;
    const read = async () => {
      await update(panel());
      if (!stopped) timer = window.setTimeout(read, 500);
    };
    const close = (e: KeyboardEvent) => {
      if (e.key === "Escape" && !e.isComposing) void dismiss().catch(report);
    };
    void read();
    window.addEventListener("keydown", close);
    return () => { stopped = true; window.clearTimeout(timer); window.removeEventListener("keydown", close); };
  }, [report, update]);
  const send: Send = command => void update(submit(command));
  return (
    <MotionConfig reducedMotion="user">
      {data && <Screen key={data.navigation.serial} data={data} send={send} report={report} />}
      {failed && <div className="error"><Notice title="BatteryShow" message={failed} close={() => setFailed("")} /></div>}
    </MotionConfig>
  );
}

createRoot(document.getElementById("root")!).render(<App />);
