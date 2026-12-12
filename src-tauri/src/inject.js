// Runs at document start in the main frame of every page the app window loads
// (dash.eekemini.com, the Cloudflare Access login, the offline page).
(() => {
  if (window.__ekShell) return;
  window.__ekShell = true;

  const invoke = (cmd, args) => {
    const t = window.__TAURI_INTERNALS__;
    return t ? t.invoke(cmd, args) : Promise.reject(new Error('no ipc'));
  };
  const onDash = location.hostname === 'dash.eekemini.com';
  const isMac = navigator.platform.toUpperCase().includes('MAC');

  // Links meant for a new tab go to the default browser instead of nowhere.
  document.addEventListener('click', (e) => {
    const a = e.target && e.target.closest && e.target.closest('a[href]');
    if (!a || a.target !== '_blank') return;
    e.preventDefault();
    invoke('open_external', { url: a.href }).catch(() => {});
  }, true);
  window.open = (url) => {
    if (url) invoke('open_external', { url: new URL(url, location.href).href }).catch(() => {});
    return null;
  };

  // No zooming: trackpad pinch (Mac gesture events, Windows ctrl+wheel) and ⌘/Ctrl +/−/0.
  const stop = (e) => e.preventDefault();
  ['gesturestart', 'gesturechange', 'gestureend'].forEach((t) => document.addEventListener(t, stop, { passive: false }));
  window.addEventListener('wheel', (e) => { if (e.ctrlKey || e.metaKey) e.preventDefault(); }, { passive: false });
  window.addEventListener('keydown', (e) => {
    if ((e.ctrlKey || e.metaKey) && ['+', '=', '-', '_', '0'].includes(e.key)) e.preventDefault();
  }, true);

  if (!onDash) return;

  // No "back" out of the dashboard: mouse back/forward buttons, Alt+←/→, Backspace outside a
  // text field, and any history.back() all stay on this page.
  const editable = (el) => el && el.closest && el.closest('input,textarea,select,[contenteditable]');
  history.pushState({ ek: 1 }, '', location.href);
  // Only re-arm at the bottom of the history; the site's own pages (#/task/…) keep their Back.
  window.addEventListener('popstate', (e) => { if (!e.state) history.pushState({ ek: 1 }, '', location.href); });
  ['mousedown', 'mouseup', 'auxclick', 'pointerup'].forEach((t) =>
    window.addEventListener(t, (e) => { if (e.button === 3 || e.button === 4) { e.preventDefault(); e.stopPropagation(); } }, true));
  window.addEventListener('keydown', (e) => {
    if (e.altKey && (e.key === 'ArrowLeft' || e.key === 'ArrowRight')) e.preventDefault();
    if (e.key === 'BrowserBack' || e.key === 'BrowserForward') e.preventDefault();
    if (e.key === 'Backspace' && !editable(e.target)) e.preventDefault();
    if ((e.metaKey) && (e.key === '[' || e.key === ']')) e.preventDefault();
  }, true);

  // F11 flips full screen. Esc leaves it, unless Esc has something in the app to close first.
  window.addEventListener('keydown', (e) => {
    if (e.key === 'F11') { e.preventDefault(); if (!e.repeat) invoke('set_full_screen', {}).catch(() => {}); }
    if (e.key === 'Escape' && !editable(e.target) && !location.hash.startsWith('#/') && !document.querySelector('#qa.open,#case.open')) {
      invoke('set_full_screen', { on: false }).catch(() => {});
    }
  }, true);

  // The web Notification API, routed to native notifications.
  class EkNotification {
    constructor(title, opts = {}) {
      this.title = String(title);
      this.body = opts.body ? String(opts.body) : '';
      invoke('notify', { title: this.title, body: this.body }).catch(() => {});
    }
    static get permission() { return 'granted'; }
    static requestPermission(cb) { if (cb) cb('granted'); return Promise.resolve('granted'); }
    close() {}
    addEventListener() {}
    removeEventListener() {}
  }
  window.Notification = EkNotification;

  // Called from the menu bar, the tray and the global shortcut.
  window.__ekQuickAdd = () => {
    const qa = document.getElementById('qa');
    if (!qa) return;
    if (!qa.classList.contains('open')) document.getElementById('plus')?.click();
    setTimeout(() => document.getElementById('qin')?.focus({ preventScroll: true }), 80);
  };
  window.__ekSync = () => document.getElementById('syncb')?.click();

  // 6 AM nudge, built from the brief the Worker precomputes.
  window.__ekMorning = async () => {
    try {
      const res = await fetch('/api/state?cached=1');
      if (!res.ok || res.redirected) return;
      const s = await res.json();
      const today = s.today;
      const tasks = (s.tasks || []).filter((t) => t.due && t.due.date);
      const due = tasks.filter((t) => t.due.date.slice(0, 10) === today).length;
      const late = tasks.filter((t) => t.due.date.slice(0, 10) < today).length;
      const parts = [];
      parts.push(due ? `${due} task${due === 1 ? '' : 's'} today` : 'Nothing due today');
      if (late) parts.push(`${late} overdue`);
      invoke('notify', { title: 'Good morning, ek', body: parts.join(' · ') }).catch(() => {});
    } catch {}
  };

  // Keyboard: ⌘N / Ctrl+N opens quick add (the Mac menu bar also handles it).
  document.addEventListener('keydown', (e) => {
    const mod = isMac ? e.metaKey : e.ctrlKey;
    if (mod && !e.shiftKey && !e.altKey && e.key.toLowerCase() === 'n') {
      e.preventDefault();
      window.__ekQuickAdd();
    }
  });

  const ready = () => {
    document.documentElement.classList.add('ek-desktop');
    const css = document.createElement('style');
    css.textContent = [
      // Desktop apps don't select UI text or show link cursors on buttons.
      'html.ek-desktop body{-webkit-user-select:none;user-select:none;cursor:default}',
      'html.ek-desktop input,html.ek-desktop textarea,html.ek-desktop [contenteditable]{-webkit-user-select:text;user-select:text}',
      'html.ek-desktop button,html.ek-desktop [role=button]{cursor:default}',
    ].join('\n');
    document.head.appendChild(css);

    // Keep the title bar the same colour as the app (light and dark mode).
    const meta = document.querySelector('meta[name=theme-color]');
    const sendChrome = () => meta && invoke('set_chrome', { color: meta.content }).catch(() => {});
    if (meta) new MutationObserver(sendChrome).observe(meta, { attributes: true, attributeFilter: ['content'] });
    sendChrome();
  };
  if (document.readyState === 'loading') document.addEventListener('DOMContentLoaded', ready, { once: true });
  else ready();

  // No browser-style right-click menu outside of text fields.
  document.addEventListener('contextmenu', (e) => {
    if (!e.target.closest('input,textarea,[contenteditable]') && !String(getSelection())) e.preventDefault();
  });
})();
