// Resolve System locally in each window. Keep the explicit profile setting intact.
const system = matchMedia('(prefers-color-scheme: dark)');
const root = document.documentElement;
const apply = () => {
  const dark = root.dataset.appearance === 'system' ? system.matches : root.dataset.appearance === 'dark';
  root.dataset.theme = dark ? 'dark' : 'light';
};
system.addEventListener('change', apply);
new MutationObserver(apply).observe(root, {attributes: true, attributeFilter: ['data-appearance']});
apply();
if (!location.search.includes('notes=1')) {
  const sync = prefs => {
    const mode = prefs.follow_system ? 'system' : prefs.dark ? 'dark' : 'light';
    root.dataset.appearance = mode;
    root.dataset.tint = prefs.tint || 'Linen';
    dioxus.send(prefs);
  };
  await window.__TAURI__.event.listen('notes-preferences-changed', event => sync(event.payload));
  try { sync(await window.__TAURI__.core.invoke('load_notes_preferences')); }
  catch (error) { console.error('Could not load appearance', error); }
  await new Promise(() => {});
}
