// Колір застосунку: теми для вікна застосунку й міні-плеєра (віджет в OBS не змінюється).
// Вибір зберігається в браузері вікна (localStorage) і підхоплюється всіма вікнами одразу.
(() => {
  const KEY = "pipabobik.theme";
  const THEMES = {
    plum:     { name: "Нічна слива", night: "#1c0716", surface: "#2a0d22", raised: "#3b1531", line: "#4e1f42", hot: "#ff3d9a", accent: "#d6197a", blush: "#ffb3d6", pearl: "#fdeaf4", soft: "#e3c9d8", muted: "#c592b2" },
    midnight: { name: "Північ",      night: "#0b1020", surface: "#141b33", raised: "#1e2747", line: "#2b3760", hot: "#4da3ff", accent: "#1f6fd1", blush: "#a9cdff", pearl: "#eaf2ff", soft: "#c6d3ea", muted: "#8fa1c4" },
    emerald:  { name: "Смарагд",     night: "#07140f", surface: "#0f2219", raised: "#183226", line: "#234433", hot: "#36d39a", accent: "#13935f", blush: "#a6efcd", pearl: "#e8fbf2", soft: "#c3dccf", muted: "#86ab99" },
    amber:    { name: "Бурштин",     night: "#170e06", surface: "#26170b", raised: "#352112", line: "#4a2e19", hot: "#ff9a3d", accent: "#c4610f", blush: "#ffd0a3", pearl: "#fff1e4", soft: "#e6cdb6", muted: "#b8977a" },
    lavender: { name: "Лаванда",     night: "#120b1f", surface: "#1e1433", raised: "#2b1e47", line: "#3b2a5f", hot: "#b483ff", accent: "#7d3fe0", blush: "#d8c2ff", pearl: "#f3edff", soft: "#d4c8ea", muted: "#a291c4" },
    graphite: { name: "Графіт",      night: "#111214", surface: "#1b1d21", raised: "#26292e", line: "#34383f", hot: "#ff5c8a", accent: "#d63a68", blush: "#ffb8cb", pearl: "#f2f3f5", soft: "#d3d6db", muted: "#9aa0aa" },
  };
  const VARS = ["night", "surface", "raised", "line", "hot", "accent", "blush", "pearl", "soft", "muted"];
  const okHex = (h) => typeof h === "string" && /^#[0-9a-f]{6}$/i.test(h);
  const mix = (a, b, t) => {
    const p = (h) => [1, 3, 5].map((i) => parseInt(h.slice(i, i + 2), 16));
    const x = p(a), y = p(b);
    return "#" + x.map((v, i) => Math.round(v + (y[i] - v) * t).toString(16).padStart(2, "0")).join("");
  };
  // відносна яскравість (WCAG): заливка кнопок має лишатися читабельною з білим текстом
  const lum = (h) => {
    const c = [1, 3, 5].map((i) => parseInt(h.slice(i, i + 2), 16) / 255).map((v) => (v <= 0.03928 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4));
    return 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
  };
  // свій акцент: тло «Графіту», а прогрес, кнопки й перемикачі — з вибраного кольору;
  // заливку кнопок темнішаємо, доки білий текст на ній не матиме контрасту щонайменше 4.5:1
  const custom = (hot) => {
    let t = 0.22, accent = mix(hot, "#000000", t);
    while (1.05 / (lum(accent) + 0.05) < 4.5 && t < 0.9) { t += 0.04; accent = mix(hot, "#000000", t); }
    return { ...THEMES.graphite, name: "Свій акцент", hot, accent, blush: mix(hot, "#ffffff", 0.55) };
  };
  const read = () => {
    try { return JSON.parse(localStorage.getItem(KEY) || "null") || { id: "plum" }; } catch { return { id: "plum" }; }
  };
  const resolve = (t) => (t && t.id === "custom" && okHex(t.accent) ? custom(t.accent) : THEMES[t && t.id] || THEMES.plum);
  const apply = (t) => {
    const c = resolve(t), st = document.documentElement.style;
    VARS.forEach((v) => st.setProperty("--" + v, c[v]));
    document.querySelector('meta[name="theme-color"]')?.setAttribute("content", c.night);
  };
  window.PipaTheme = {
    THEMES,
    current: read,
    resolve,
    set(t) {
      try { localStorage.setItem(KEY, JSON.stringify(t)); } catch {}
      apply(t);
    },
  };
  apply(read());
  // інше вікно (застосунок ↔ міні-плеєр) змінило тему — підхоплюємо одразу
  addEventListener("storage", (e) => { if (e.key === KEY) apply(read()); });
})();
