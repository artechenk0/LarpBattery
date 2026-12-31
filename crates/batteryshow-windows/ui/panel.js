const send = document.querySelector('#send');
const statusLine = document.querySelector('#status');
const invoke = window.__TAURI__?.core.invoke;

function report(text, error = false) {
  statusLine.textContent = text;
  statusLine.classList.toggle('error', error);
}

async function load() {
  try {
    const readings = await invoke('readings');
    document.querySelectorAll('li').forEach((item, index) => {
      const [label, value] = readings[index];
      item.querySelector('.reading span').textContent = label + '%';
      item.querySelector('progress').value = value;
    });
    report('Ready');
    requestAnimationFrame(() => requestAnimationFrame(async () => {
      const timing = await invoke('paint_time').catch(() => null);
      if (timing && statusLine.textContent === 'Ready') {
        report(`Ready · Opening ${timing[0]} · ${timing[1]} ms`);
      }
    }));
    send.disabled = false;
  } catch (error) {
    report(String(error), true);
  }
}

send.addEventListener('click', async () => {
  if (send.disabled) return;
  send.disabled = true;
  report('Sending…');
  try {
    await invoke('test_notification');
    report('Request accepted. Check Notification Center for BatteryShow.');
  } catch (error) {
    report(String(error), true);
  } finally {
    send.disabled = false;
  }
});

function dismiss() {
  invoke('dismiss').catch(error => report(String(error), true));
}
document.querySelector('#close').addEventListener('click', dismiss);
document.addEventListener('keydown', event => {
  if (event.key === 'Escape' && !event.repeat) dismiss();
});

if (invoke) load();
else report('Open this window from BatteryShow.exe.', true);
