// Святкові написи у вікні застосунку: один на день, лише без трансляції; закриваються тільки кліком.
// Усе — CSS і SVG; анімації грають один раз (крім снігу й легкого мерехтіння, поки напис відкритий).
window.PipaUi = (() => {
  const CSS = `
@font-face{font-family:"PB Serif";font-style:italic;font-weight:600;font-display:swap;src:url(BASE/f/pd-cyr.woff2) format("woff2");unicode-range:U+0301,U+0400-045F,U+0490-0491,U+04B0-04B1,U+2116}
@font-face{font-family:"PB Serif";font-style:italic;font-weight:600;font-display:swap;src:url(BASE/f/pd-lat.woff2) format("woff2");unicode-range:U+0000-00FF,U+0131,U+0152-0153,U+02BB-02BC,U+02C6,U+02DA,U+02DC,U+2000-206F,U+20AC,U+2122,U+2191,U+2193,U+2212,U+2215,U+FEFF,U+FFFD}
@font-face{font-family:"PB Hand";font-weight:600;font-display:swap;src:url(BASE/f/cv-cyr.woff2) format("woff2");unicode-range:U+0301,U+0400-045F,U+0490-0491,U+04B0-04B1,U+2116}
@font-face{font-family:"PB Hand";font-weight:600;font-display:swap;src:url(BASE/f/cv-lat.woff2) format("woff2");unicode-range:U+0000-00FF,U+2000-206F}
.pbs{position:fixed;inset:0;z-index:90;display:flex;flex-direction:column;align-items:center;justify-content:center;gap:18px;padding:28px;cursor:pointer;overflow:hidden;
  background:radial-gradient(circle at 50% 42%,rgba(70,12,52,.84),rgba(14,3,11,.95));backdrop-filter:blur(5px);animation:pbsIn .5s ease both;color:#fdeaf4;-webkit-user-select:none;user-select:none}
.pbs.out{animation:pbsOut .6s ease forwards}
@keyframes pbsIn{from{opacity:0}}@keyframes pbsOut{to{opacity:0;visibility:hidden}}
.pbs .hint{position:absolute;bottom:14px;left:0;right:0;text-align:center;font:500 12.5px system-ui,"Segoe UI",sans-serif;color:rgba(253,234,244,.55);opacity:0;animation:pbF .6s 2.6s forwards}
.pbs .ly{font:italic 600 32px/1.18 "PB Serif","Playfair Display",Georgia,serif;text-align:center;text-shadow:0 0 22px rgba(255,61,154,.55);text-wrap:balance;margin:0;position:relative;z-index:2}
.pbs .ly{font-variant-numeric:lining-nums}.pbs .ly.big{font-size:44px}.pbs .ly.sm{font-size:22px;line-height:1.3;text-shadow:0 0 14px rgba(255,61,154,.4)}.pbs .ly.xs{font-size:19px;line-height:1.35}
.pbs .hand{font:600 30px/1.2 "PB Hand",Caveat,cursive;color:#ffb3d6;text-align:center;margin:0;position:relative;z-index:2}
.pbs .caps{font-style:normal;letter-spacing:.06em;color:#ffb3d6}
.pbs .w{display:inline-block;opacity:0;animation:pbW .8s cubic-bezier(.2,.7,.2,1) forwards;animation-delay:var(--d)}
@keyframes pbW{from{opacity:0;filter:blur(8px);transform:translateY(14px)}to{opacity:1;filter:none;transform:none}}
@keyframes pbF{to{opacity:1}}
.pbs .pop{opacity:0;animation:pbP .55s cubic-bezier(.3,1.6,.5,1) forwards;animation-delay:var(--d);transform-box:fill-box;transform-origin:center}
@keyframes pbP{from{opacity:0;transform:scale(.3)}to{opacity:1;transform:scale(1)}}
.pbs .draw{stroke-dasharray:var(--len);stroke-dashoffset:var(--len);animation:pbD var(--t,1.2s) ease-out forwards;animation-delay:var(--d)}
@keyframes pbD{to{stroke-dashoffset:0}}
.pbs .tw{opacity:0;animation:pbP .5s cubic-bezier(.3,1.6,.5,1) forwards,pbTw 1.6s ease-in-out 4;animation-delay:var(--d),calc(var(--d) + .6s);transform-box:fill-box;transform-origin:center}
@keyframes pbTw{50%{transform:scale(.7);opacity:.6}}
.pbs .float{position:absolute;bottom:-30px;opacity:0;animation:pbUp var(--t,4s) ease-in forwards;animation-delay:var(--d)}
@keyframes pbUp{0%{opacity:0;transform:translateY(0) scale(.8)}15%{opacity:1}100%{opacity:0;transform:translateY(-620px) translateX(var(--x,0)) scale(1.1)}}
.pbs .fall{position:absolute;top:-30px;opacity:0;animation:pbFall var(--t,3s) cubic-bezier(.4,0,.6,1) forwards;animation-delay:var(--d)}
@keyframes pbFall{0%{opacity:0;transform:translateY(0) rotate(0)}10%{opacity:1}100%{opacity:1;transform:translateY(var(--y,760px)) rotate(var(--r,0deg))}}
.pbs .snow{position:absolute;top:-12px;border-radius:50%;background:#fff;opacity:.85;animation:pbSnow var(--t) linear infinite;animation-delay:var(--d)}
@keyframes pbSnow{0%{transform:translate(0,0)}50%{transform:translate(var(--x),50vh)}100%{transform:translate(0,105vh)}}
.pbs .burst{position:absolute;left:50%;top:46%;opacity:0;animation:pbB 1.2s ease-out forwards;animation-delay:var(--d)}
@keyframes pbB{0%{opacity:1;transform:translate(-50%,-50%) scale(.4)}100%{opacity:0;transform:translate(calc(-50% + var(--x)),calc(-50% + var(--y))) scale(1) rotate(var(--r))}}
.pbs .paw{position:absolute;opacity:0;animation:pbPaw 2.6s ease forwards;animation-delay:var(--d)}
@keyframes pbPaw{0%{opacity:0;transform:scale(.4) rotate(var(--r))}12%{opacity:.95;transform:scale(1) rotate(var(--r))}70%{opacity:.85}100%{opacity:0;transform:scale(1) rotate(var(--r))}}
.pbs .peek{position:absolute;bottom:-10px;left:50%;transform:translate(-50%,100%);animation:pbPeek .9s cubic-bezier(.3,1.4,.5,1) var(--d,1.6s) forwards}
@keyframes pbPeek{to{transform:translate(-50%,0)}}
.pbs .blink{animation:pbBl 3s 2.6s 6;transform-box:fill-box;transform-origin:center}
@keyframes pbBl{0%,92%,100%{transform:scaleY(1)}95%{transform:scaleY(.1)}}
.pbs .wig{animation:pbWig 1.4s ease-in-out 2.2s 3;transform-box:fill-box;transform-origin:50% 100%}
@keyframes pbWig{25%{transform:rotate(-8deg)}75%{transform:rotate(8deg)}}
.pbs .drop{animation:pbDrop .9s cubic-bezier(.3,1.5,.5,1) var(--d,.2s) both}
@keyframes pbDrop{from{transform:translateY(-460px)}}
.pbs .rise{opacity:0;animation:pbRise 1s cubic-bezier(.25,1.4,.4,1) var(--d,.3s) forwards}
@keyframes pbRise{from{opacity:0;transform:translateY(60px) scale(.6)}to{opacity:1;transform:none}}
.pbs .lid{transform-box:fill-box;transform-origin:30% 100%;animation:pbLid .9s cubic-bezier(.4,0,.2,1) 1.25s forwards}
@keyframes pbLid{to{transform:translate(-70px,-170px) rotate(-38deg);opacity:0}}
.pbs .gift{position:relative;width:240px;height:300px}
.pbs .gbox{position:absolute;left:30px;bottom:0;animation:pbDrop .9s cubic-bezier(.3,1.5,.5,1) .2s both,pbOut .6s ease 2.3s forwards}
@keyframes pbOut{to{opacity:0;transform:translateY(40px)}}
.pbs .polar{position:absolute;left:50%;bottom:70px;width:200px;padding:10px 10px 34px;background:#fff8fb;border-radius:4px;box-shadow:0 18px 40px rgba(0,0,0,.45);transform:translate(-50%,40px) scale(.2);opacity:0;animation:pbPol 1s cubic-bezier(.25,1.4,.4,1) 1.55s forwards}
.pbs .polar img{display:block;width:100%;height:210px;object-fit:cover;border-radius:2px}
.pbs .polar i{position:absolute;left:0;right:0;bottom:4px;text-align:center;font:600 22px "PB Hand",Caveat,cursive;color:#b0125e}
@keyframes pbPol{to{transform:translate(-50%,-70px) scale(1) rotate(-4deg);opacity:1}}
.pbs .photo{width:min(320px,78vw);border-radius:18px;overflow:hidden;box-shadow:0 20px 50px rgba(0,0,0,.5),0 0 0 3px rgba(255,179,214,.5);opacity:0;animation:pbRise 1s cubic-bezier(.25,1.4,.4,1) .3s forwards}
.pbs .photo img{display:block;width:100%;animation:pbZoom 6s ease-out 1s forwards}
@keyframes pbZoom{to{transform:scale(1.16)}}
.pbs .bub{max-width:300px;padding:12px 16px;border-radius:18px;font:600 19px/1.35 system-ui,"Segoe UI",sans-serif;opacity:0;animation:pbRise .7s cubic-bezier(.25,1.4,.4,1) forwards;animation-delay:var(--d)}
.pbs .bub.l{align-self:flex-start;margin-left:24px;background:#d6197a;border-bottom-left-radius:4px}
.pbs .bub.r{align-self:flex-end;margin-right:24px;background:#5b2a8c;border-bottom-right-radius:4px}
.pbs .dots{display:inline-flex;gap:4px;padding:12px 14px;border-radius:16px;background:rgba(255,255,255,.12);opacity:0;animation:pbDots 1s ease forwards;animation-delay:var(--d)}
.pbs .dots i{width:7px;height:7px;border-radius:50%;background:#fdeaf4;animation:pbJump .9s infinite}
.pbs .dots i:nth-child(2){animation-delay:.15s}.pbs .dots i:nth-child(3){animation-delay:.3s}
@keyframes pbDots{0%,100%{opacity:0}15%,80%{opacity:1}}@keyframes pbJump{50%{transform:translateY(-4px)}}
.pbs .wave{display:inline-block;animation:pbWave 1s ease-in-out infinite;animation-delay:var(--d)}
@keyframes pbWave{50%{transform:translateY(-10px)}}
.pbs .flick{animation:pbFlick 2.4s steps(1) infinite}
@keyframes pbFlick{0%,100%{opacity:1}8%{opacity:.25}10%{opacity:1}52%{opacity:.4}54%{opacity:1}56%{opacity:.2}58%{opacity:1}}
.pbs .bat{position:absolute;left:-60px;animation:pbBat var(--t,4s) linear forwards;animation-delay:var(--d)}
@keyframes pbBat{0%{transform:translate(0,0)}25%{transform:translate(25vw,-30px)}50%{transform:translate(50vw,20px)}75%{transform:translate(75vw,-20px)}100%{transform:translate(calc(100vw + 120px),0)}}
.pbs .flame{transform-box:fill-box;transform-origin:50% 100%;animation:pbFl .18s ease-in-out infinite alternate}
@keyframes pbFl{to{transform:scaleY(1.12) scaleX(.92)}}
.pbs .fly{position:absolute;width:6px;height:6px;border-radius:50%;background:#ffe9a8;box-shadow:0 0 12px 4px rgba(255,214,120,.6);opacity:0;animation:pbFly var(--t,5s) ease-in-out infinite;animation-delay:var(--d)}
@keyframes pbFly{0%,100%{opacity:0;transform:translate(0,0)}30%,70%{opacity:1}50%{transform:translate(var(--x),var(--y))}}
.pbs .beat{animation:pbBeat 1.1s ease-in-out 2.4s infinite;transform-box:fill-box;transform-origin:center}
@keyframes pbBeat{0%,100%{transform:scale(1)}15%{transform:scale(1.08)}30%{transform:scale(.98)}45%{transform:scale(1.05)}}
.pbs .stamp{opacity:0;animation:pbStamp .5s cubic-bezier(.3,1.7,.5,1) forwards;animation-delay:var(--d);transform-box:fill-box;transform-origin:center}
@keyframes pbStamp{from{opacity:0;transform:scale(2.4) rotate(-20deg)}to{opacity:1;transform:scale(1) rotate(-12deg)}}
.pbs .letter{position:relative;width:min(360px,88vw);padding:22px 22px 24px;background:#fff8fb;color:#4a1438;border-radius:6px;box-shadow:0 20px 50px rgba(0,0,0,.45);opacity:0;animation:pbRise 1s cubic-bezier(.25,1.2,.4,1) .9s forwards}
.pbs .letter .hand{color:#7a1450;font-size:25px;line-height:1.28;text-align:left}
.pbs .vid{width:auto;height:min(64vh,560px);aspect-ratio:9/16;border-radius:16px;overflow:hidden;background:#000;box-shadow:0 20px 50px rgba(0,0,0,.6);opacity:0;animation:pbRise .9s ease forwards;animation-delay:var(--d)}
.pbs .vid video{width:100%;height:100%;object-fit:cover;display:block}
.pbs .sound{position:absolute;top:14px;right:14px;height:36px;padding:0 14px;border-radius:999px;border:0;background:rgba(255,255,255,.14);color:#fdeaf4;font:600 13px system-ui,"Segoe UI",sans-serif;cursor:pointer}
@media (prefers-reduced-motion:reduce){.pbs *{animation-duration:.01s!important;animation-delay:0s!important;animation-iteration-count:1!important}}`;

  // ── будівельні блоки ──
  const words = (text, start, step = 0.09) => text.split(" ").map((w, i) => `<span class="w" style="--d:${(start + i * step).toFixed(2)}s">${w}</span>`).join(" ");
  const line = (text, start, cls = "", step) => `<p class="ly ${cls}">${words(text, start, step)}</p>`;
  const heartSvg = (fill = "#ff3d9a", s = 22) => `<svg width="${s}" height="${Math.round(s * 0.92)}" viewBox="0 0 24 22"><path d="M12 21s-8.5-5.2-10.6-10.5C-.1 5.5 2.6 1 6.8 1c2.3 0 4 1.2 5.2 3.1C13.2 2.2 14.9 1 17.2 1c4.2 0 6.9 4.5 5.4 9.5C20.5 15.8 12 21 12 21z" fill="${fill}"/></svg>`;
  const star = (x, y, d, s = 1, fill = "#ffb3d6") => `<g transform="translate(${x} ${y}) scale(${s})"><path class="tw" style="--d:${d}s" d="M0 -14 l4 10 10 4 -10 4 -4 10 -4 -10 -10 -4 10 -4z" fill="${fill}"/></g>`;
  const floats = (n, from = 0.6, maker = (i) => heartSvg(i % 3 ? "#ff3d9a" : "#ffb3d6")) => Array.from({ length: n }, (_, i) => `<div class="float" style="left:${6 + ((i * 37) % 86)}%;--d:${(from + i * 0.33).toFixed(2)}s;--t:${(3.6 + (i % 3) * 0.6).toFixed(1)}s;--x:${(i % 2 ? 1 : -1) * (10 + ((i * 7) % 30))}px">${maker(i)}</div>`).join("");
  const burst = (n, d, maker) => Array.from({ length: n }, (_, i) => { const a = (i / n) * Math.PI * 2, r = 110 + (i % 3) * 32; return `<div class="burst" style="--d:${d}s;--x:${Math.round(Math.cos(a) * r)}px;--y:${Math.round(Math.sin(a) * r)}px;--r:${i * 40}deg">${maker(i)}</div>`; }).join("");
  const confetti = (i) => `<svg width="12" height="12"><rect width="12" height="${i % 2 ? 12 : 6}" rx="2" fill="${["#ffc83d", "#ff3d9a", "#8ff0c8", "#b78cff"][i % 4]}"/></svg>`;
  const svg = (w, h, body, extra = "") => `<svg width="${w}" height="${h}" viewBox="0 0 ${w} ${h}" aria-hidden="true" ${extra}>${body}</svg>`;
  const pawSvg = `<svg width="42" height="40" viewBox="0 0 42 40"><ellipse cx="21" cy="27" rx="11" ry="9" fill="#ffb3d6"/><ellipse cx="8" cy="14" rx="4.6" ry="5.8" fill="#ffb3d6"/><ellipse cx="16.5" cy="7" rx="4.6" ry="5.8" fill="#ffb3d6"/><ellipse cx="25.5" cy="7" rx="4.6" ry="5.8" fill="#ffb3d6"/><ellipse cx="34" cy="14" rx="4.6" ry="5.8" fill="#ffb3d6"/></svg>`;
  const coin = `<svg width="34" height="34" viewBox="0 0 34 34"><circle cx="17" cy="17" r="16" fill="#f5b820"/><circle cx="17" cy="17" r="12.5" fill="#ffd45c" stroke="#e0a210" stroke-width="1.5"/><text x="17" y="23" text-anchor="middle" font-size="16" font-weight="700" fill="#b9800a" font-family="system-ui">₴</text></svg>`;
  const bill = `<svg width="58" height="30" viewBox="0 0 58 30"><rect width="58" height="30" rx="3" fill="#7fc98a"/><rect x="3" y="3" width="52" height="24" rx="2" fill="none" stroke="#4f9a5d" stroke-width="1.5"/><circle cx="29" cy="15" r="7" fill="#a6dcae" stroke="#4f9a5d"/></svg>`;
  const candy = (c) => `<svg width="58" height="30" viewBox="0 0 58 30"><path d="M14 15 L2 5 L4 15 L2 25 Z M44 15 L56 5 L54 15 L56 25 Z" fill="${c}" opacity=".85"/><ellipse cx="29" cy="15" rx="16" ry="12" fill="${c}"/><path d="M19 8 q10 14 20 0" stroke="#fff" stroke-width="2" fill="none" opacity=".5"/></svg>`;
  const bubble = (s) => `<svg width="${s}" height="${s}" viewBox="0 0 40 40"><circle cx="20" cy="20" r="18" fill="rgba(200,230,255,.16)" stroke="rgba(230,245,255,.7)" stroke-width="1.5"/><ellipse cx="13" cy="12" rx="5" ry="3" fill="#fff" opacity=".8" transform="rotate(-30 13 12)"/></svg>`;
  const bat = `<svg width="54" height="26" viewBox="0 0 54 26"><path d="M27 8 c3-6 6-6 6 0 c6-6 14-8 21-4 c-6 2-8 8-8 14 c-4-4-9-4-12 0 c-2-3-5-4-7-4 c-2 0-5 1-7 4 c-3-4-8-4-12 0 c0-6-2-12-8-14 c7-4 15-2 21 4 c0-6 3-6 6 0z" fill="#1a0b16"/></svg>`;
  const daisy = (x, h, d, s = 1) => {
    const petals = Array.from({ length: 14 }, (_, i) => `<g transform="rotate(${(i * 360) / 14})"><ellipse class="pop" style="--d:${(d + 1 + i * 0.05).toFixed(2)}s" cx="0" cy="-17" rx="5.6" ry="15" fill="#fffaf2" stroke="#f1dfe8" stroke-width=".8"/></g>`).join("");
    return `<g transform="translate(${x} 300) scale(${s})"><g>
      <path class="draw" style="--len:${h + 20};--d:${d}s;--t:1s" d="M0 0 C 6 ${-h * 0.35} -6 ${-h * 0.7} 0 ${-h}" fill="none" stroke="#5aa860" stroke-width="4" stroke-linecap="round"/>
      <path class="pop" style="--d:${d + 0.6}s" d="M1 ${-h * 0.35} q 26 -14 34 -2 q -14 12 -34 2z" fill="#6cbb6a"/>
      <path class="pop" style="--d:${d + 0.75}s" d="M-1 ${-h * 0.55} q -26 -14 -32 0 q 14 10 32 0z" fill="#5aa860"/>
      <g transform="translate(0 ${-h})">${petals}<circle class="pop" style="--d:${(d + 1.7).toFixed(2)}s" r="9" fill="#ffc83d"/><circle class="pop" style="--d:${(d + 1.8).toFixed(2)}s" r="4" cx="-2" cy="-2" fill="#ffe082"/></g></g></g>`;
  };
  const snow = (n) => Array.from({ length: n }, (_, i) => { const s = 3 + (i * 7) % 6; return `<i class="snow" style="left:${(i * 53) % 100}%;width:${s}px;height:${s}px;--t:${(7 + (i % 5) * 1.6).toFixed(1)}s;--d:${(-(i * 0.47) % 9).toFixed(2)}s;--x:${(i % 2 ? 1 : -1) * (14 + (i * 5) % 26)}px;opacity:${(0.5 + (i % 4) * 0.12).toFixed(2)}"></i>`; }).join("");

  // ── 28 написів. Тексти — як написав автор, літера в літеру ──
  const S = {
    1: { song: true, html: () => `${snow(70)}
      ${svg(120, 120, `<g stroke="#e8f4ff" stroke-width="5" stroke-linecap="round" fill="none" class="pop" style="--d:.3s">${[0, 60, 120].map((a) => `<path transform="rotate(${a} 60 60)" d="M60 14v92M60 30l-12-12M60 30l12-12M60 90l-12 12M60 90l12 12"/>`).join("")}</g><circle cx="60" cy="60" r="7" fill="#e8f4ff" class="pop" style="--d:.5s"/>`)}
      ${line("З першим днем зими", 0.9, "big", 0.14)}${line("Бобік, не забувай яка ти класна", 2.6, "sm", 0.12)}` },
    2: { html: () => `${svg(260, 190, `<path class="draw" style="--len:300;--d:1.9s;--t:1.1s" d="M45 85 Q130 190 215 85" fill="none" stroke="#ff3d9a" stroke-width="11" stroke-linecap="round"/>${star(91, 54, 1.7)}${star(171, 54, 1.95)}`)}
      ${line("Ну ти і бобік, шо така сумна,", 0.3, "sm", 0.11)}${line("посміхнись", 2.8, "big")}${floats(9, 3.2)}` },
    3: { html: () => [[40, 640, -20], [96, 590, -10], [130, 520, -25], [190, 470, -12], [228, 400, -28], [290, 350, -14], [326, 280, -30], [390, 230, -16]].map(([x, y, r], i) => `<div class="paw" style="left:${x}px;top:${y}px;--d:${(0.2 + i * 0.22).toFixed(2)}s;--r:${r}deg">${pawSvg}</div>`).join("")
      + `${line("Мяв,", 1.2)}${line("піпа попа", 1.55, "", 0.14)}
      <div class="peek" style="--d:1.6s">${svg(190, 150, `<path d="M28 70 L38 8 L78 44 Z M162 70 L152 8 L112 44 Z" fill="#2b1a26"/><path d="M40 52 L44 24 L64 42 Z M150 52 L146 24 L126 42 Z" fill="#ff8fc2"/><ellipse cx="95" cy="110" rx="80" ry="72" fill="#2b1a26"/><ellipse class="blink" cx="66" cy="96" rx="11" ry="14" fill="#c8f56b"/><ellipse class="blink" cx="124" cy="96" rx="11" ry="14" fill="#c8f56b"/><ellipse cx="66" cy="98" rx="4" ry="11" fill="#140a10"/><ellipse cx="124" cy="98" rx="4" ry="11" fill="#140a10"/><path d="M88 118 h14 l-7 8z" fill="#ff8fc2"/><path d="M40 118 h28 M40 128 l28 -4 M150 118 h-28 M150 128 l-28 -4" stroke="#e8d6e0" stroke-width="2" stroke-linecap="round" opacity=".7"/>`)}</div>` },
    4: { html: () => `<div class="rise" style="--d:.2s">${svg(200, 250, `<defs><clipPath id="pbm"><ellipse cx="100" cy="92" rx="66" ry="80"/></clipPath><linearGradient id="pbg" x1="0" y1="0" x2="1" y2="1"><stop offset="0" stop-color="#ffe3f0"/><stop offset="1" stop-color="#c58bff"/></linearGradient></defs>
        <rect x="88" y="168" width="24" height="76" rx="10" fill="#ff3d9a"/><ellipse cx="100" cy="92" rx="78" ry="92" fill="#ff3d9a"/><ellipse cx="100" cy="92" rx="66" ry="80" fill="url(#pbg)"/>
        <g clip-path="url(#pbm)"><rect x="-80" y="-20" width="34" height="240" fill="#fff" opacity=".55" transform="rotate(20)"><animate attributeName="x" from="-80" to="260" dur="1.4s" begin="1.2s" fill="freeze"/></rect></g>
        ${star(30, 30, 1.5)}${star(178, 60, 1.8, 0.8)}${star(170, 190, 2.1, 0.9)}${star(22, 150, 2.3, 0.7)}`)}</div>
      ${line("Ти така красіва блінм", 1.6, "", 0.13)}` },
    5: { html: () => `<div class="rise" style="--d:.2s">${svg(220, 230, `<rect x="86" y="18" width="48" height="34" rx="6" fill="#2b1a26"/><rect x="96" y="52" width="28" height="16" fill="#c7a3b8"/><rect x="40" y="66" width="140" height="150" rx="22" fill="rgba(255,200,230,.35)" stroke="#ffd1e6" stroke-width="3"/><rect x="40" y="130" width="140" height="86" rx="18" fill="rgba(255,61,154,.55)"/><rect x="70" y="100" width="80" height="44" rx="6" fill="#fff8fb"/><text x="110" y="128" text-anchor="middle" font-family="Georgia,serif" font-style="italic" font-size="20" fill="#7a1450">niche</text><rect x="54" y="78" width="12" height="110" rx="6" fill="#fff" opacity=".4"/>`)}</div>
      ${Array.from({ length: 12 }, (_, i) => `<div class="burst" style="--d:${(1 + i * 0.08).toFixed(2)}s;--x:${150 + (i % 4) * 30}px;--y:${-120 + (i % 5) * 24}px;--r:0deg;top:34%"><svg width="10" height="10"><circle cx="5" cy="5" r="${3 + (i % 3)}" fill="#ffe3f0" opacity=".8"/></svg></div>`).join("")}
      <p class="ly">${words("Ти така", 1.5)} <span class="w caps" style="--d:1.9s">НІШЕВА,</span> ${words("зайка", 2.3)}</p>` },
    6: { counter: true, html: () => `<div class="rise" style="--d:.2s;display:flex;align-items:center;gap:12px;padding:14px 22px;border-radius:999px;background:rgba(255,255,255,.08);box-shadow:0 0 0 1px rgba(255,255,255,.1)">
        <i style="width:12px;height:12px;border-radius:50%;background:#ff3b5c;box-shadow:0 0 12px #ff3b5c"></i>${svg(28, 28, `<circle cx="14" cy="10" r="6" fill="#ffb3d6"/><path d="M3 27c1-7 5-10 11-10s10 3 11 10z" fill="#ffb3d6"/>`)}
        <b data-count style="font:700 40px/1 system-ui,'Segoe UI',sans-serif;font-variant-numeric:tabular-nums;min-width:4ch">1</b></div>
      ${line("Хіба маленькі бобіки мають такий онлайн", 1.2, "sm", 0.12)}${floats(10, 2.4)}` },
    7: { html: (b) => `<div class="gift">
        <svg class="gbox" width="180" height="170" viewBox="0 0 180 170" aria-hidden="true"><rect x="10" y="50" width="160" height="118" rx="8" fill="#d6197a"/><rect x="80" y="50" width="20" height="118" fill="#ffd1e6"/>
          <g class="lid"><rect x="0" y="30" width="180" height="30" rx="7" fill="#ff3d9a"/><rect x="80" y="30" width="20" height="30" fill="#ffe3f0"/><path d="M90 30 C 60 -6 40 22 90 30 C 140 22 120 -6 90 30Z" fill="#ffe3f0" stroke="#ffb3d6" stroke-width="2"/></g></svg>
        <div class="polar"><img src="${b}/m/7.webp" alt=""><i>зайчик ♡</i></div></div>
      ${burst(14, 1.55, (i) => (i % 2 ? heartSvg("#ffb3d6", 16) : confetti(i)))}
      <p class="ly sm" style="margin-top:-70px">${words("Диви, а це твій зайчик, правда класний?", 2.3, 0.12)}</p>` },
    8: { html: () => `${line("Шо ти зайчик?", 0.4, "big", 0.16)}
      <div class="peek" style="--d:1s">${svg(200, 210, `<g class="wig"><ellipse cx="70" cy="80" rx="26" ry="78" fill="#f6eef3" transform="rotate(-10 70 150)"/><ellipse cx="70" cy="84" rx="13" ry="60" fill="#ffb3d6" transform="rotate(-10 70 150)"/></g><g><ellipse cx="132" cy="80" rx="26" ry="78" fill="#f6eef3" transform="rotate(14 132 150)"/><ellipse cx="132" cy="84" rx="13" ry="60" fill="#ffb3d6" transform="rotate(14 132 150)"/></g><ellipse cx="100" cy="205" rx="80" ry="58" fill="#f6eef3"/>`)}</div>
      ${floats(6, 1.8)}` },
    9: { html: () => Array.from({ length: 22 }, (_, i) => `<div class="fall" style="left:${(i * 41) % 92}%;--d:${(0.1 + i * 0.12).toFixed(2)}s;--t:${(2.2 + (i % 4) * 0.4).toFixed(1)}s;--y:${560 + (i % 5) * 50}px;--r:${(i % 2 ? 1 : -1) * (90 + i * 20)}deg">${i % 3 ? coin : bill}</div>`).join("")
      + line("Шо там з дєньгамі?", 1.4, "big", 0.15) },
    10: { html: () => `${svg(150, 110, `<text class="pop" style="--d:.2s" x="10" y="100" font-family="Georgia,serif" font-size="150" fill="#ff3d9a">“</text>`)}
      ${line("Я їбала рот в сраку", 0.8, "", 0.14)}
      <p class="hand rise" style="--d:2s;align-self:flex-end;margin-right:13%">(С) Піпка</p>
      ${svg(160, 20, `<path class="draw" style="--len:170;--d:2.6s;--t:.8s" d="M6 12 q40 -10 80 0 t70 -2" fill="none" stroke="#ffb3d6" stroke-width="3" stroke-linecap="round"/>`, 'style="align-self:flex-end;margin:-18px 12% 0 0"')}` },
    11: { html: () => `${line("Шо? Запускаєшся?", 0.3, "", 0.16)}
      <div style="position:absolute;left:50%;bottom:-180px;transform:translateX(-50%)"><div style="animation:pbLaunch 3s cubic-bezier(.5,0,.6,1) 1s forwards">${svg(90, 200, `<path d="M45 4 C 70 30 72 80 66 130 H24 C 18 80 20 30 45 4Z" fill="#fdeaf4"/><circle cx="45" cy="64" r="12" fill="#5b2a8c" stroke="#ff3d9a" stroke-width="4"/><path d="M24 104 L4 140 L26 132Z M66 104 L86 140 L64 132Z" fill="#ff3d9a"/><g class="flame"><path d="M30 130 Q45 196 60 130Z" fill="#ffc83d"/><path d="M37 130 Q45 172 53 130Z" fill="#fff3c4"/></g>`)}</div></div>
      <style>@keyframes pbLaunch{to{transform:translateY(-1100px)}}</style>
      ${line("Ну ти маладєц", 3.2, "big", 0.15)}${burst(12, 3.4, confetti)}` },
    12: { html: () => `<div class="drop" style="--d:.2s">${svg(170, 200, `<path d="M40 20 H130 V70 C130 110 100 128 85 128 C70 128 40 110 40 70Z" fill="#ffc83d"/><path d="M40 34 C10 34 10 84 46 88 M130 34 C160 34 160 84 124 88" fill="none" stroke="#ffc83d" stroke-width="9"/><rect x="74" y="126" width="22" height="34" fill="#e0a210"/><rect x="48" y="158" width="74" height="22" rx="5" fill="#b0125e"/><text x="85" y="86" text-anchor="middle" font-family="system-ui" font-weight="800" font-size="34" fill="#b9800a">№1</text><rect x="52" y="26" width="10" height="60" rx="5" fill="#fff" opacity=".45"/>${star(150, 18, 1.3)}${star(18, 120, 1.6, 0.8)}`)}</div>
      ${line("Ти сама класна бобікуся яку я знаю", 1.2, "sm", 0.12)}${burst(16, 0.9, confetti)}` },
    13: { html: (b) => `<div class="photo"><img src="${b}/m/13.webp" alt=""></div>${line("Іди сюда, барбосік", 1.3, "", 0.16)}${floats(6, 2)}` },
    14: { html: () => `<div style="display:flex;flex-direction:column;gap:12px;width:100%;max-width:420px">
        <span class="dots" style="--d:.2s;align-self:flex-start;margin-left:24px"><i></i><i></i><i></i></span>
        <div class="bub l" style="--d:1.2s;margin-top:-50px">- Як питає яка: як ти як?</div>
        <span class="dots" style="--d:2.4s;align-self:flex-end;margin-right:24px"><i></i><i></i><i></i></span>
        <div class="bub r" style="--d:3.4s;margin-top:-50px">- Як як? Як як</div></div>` },
    15: { html: () => `<div class="rise" style="--d:.2s">${svg(190, 130, `<g class="wig"><rect x="15" y="20" width="160" height="96" rx="22" fill="#ffd45c"/><rect x="15" y="20" width="160" height="34" rx="16" fill="#7fc98a"/>${[[50, 78, 7], [86, 92, 5], [120, 74, 8], [150, 96, 5], [64, 102, 4], [104, 104, 6]].map(([x, y, r]) => `<circle cx="${x}" cy="${y}" r="${r}" fill="#e8b830"/>`).join("")}</g>`)}</div>
      ${floats(14, 0.6, (i) => bubble(18 + (i % 4) * 10))}${line("Ось тобі мочалка, щоб помити себе", 1.2, "sm", 0.12)}` },
    16: { html: () => `${Array.from({ length: 9 }, (_, i) => `<div class="fall" style="left:${18 + (i * 27) % 62}%;--d:${(0.2 + i * 0.22).toFixed(2)}s;--t:1.6s;--y:${408 + (i % 3) * 12}px;--r:${(i % 2 ? 1 : -1) * 200}deg">${candy(["#ff3d9a", "#b78cff", "#ffc83d"][i % 3])}</div>`).join("")}
      ${svg(220, 90, `<path d="M10 20 H210 C 200 70 160 86 110 86 C 60 86 20 70 10 20Z" fill="#5b2a8c"/><ellipse cx="110" cy="20" rx="100" ry="12" fill="#7a3fb0"/>`, 'style="margin-top:220px"')}
      ${line("Оплата тобі за трансляцію пів обсосані канфєти", 2.4, "sm", 0.11)}` },
    17: { html: () => `${svg(200, 90, `<rect x="10" y="20" width="180" height="66" rx="6" fill="#ff8fc2"/><path class="pop" style="--d:.3s" d="M10 22 L100 70 L190 22" fill="#ffb3d6" stroke="#d6197a" stroke-width="2"/>${`<g class="pop" style="--d:.5s">${heartSvg("#d6197a", 26).replace("<svg", '<svg x="87" y="40"')}</g>`}`)}
      <div class="letter"><p class="hand">${words("Я думав чи це писати, але варто тобі зізнатись. Твоя мама спочатку платила нам з Санчо по 4.50, щоб ми з тобою спілкувались, але ти занадто прикольненька, то тепер ми безплатні друзі", 1.6, 0.16)}</p></div>` },
    18: { html: () => `<div class="rise" style="--d:.2s">${svg(230, 190, `<rect x="20" y="10" width="190" height="170" rx="8" fill="#fff8fb"/><rect x="44" y="34" width="120" height="10" rx="5" fill="#e9cfdd"/><rect x="44" y="58" width="142" height="8" rx="4" fill="#f1dfe8"/><rect x="44" y="76" width="130" height="8" rx="4" fill="#f1dfe8"/><rect x="44" y="94" width="100" height="8" rx="4" fill="#f1dfe8"/>
        <g class="stamp" style="--d:1.1s"><circle cx="160" cy="138" r="34" fill="none" stroke="#d6197a" stroke-width="5"/><circle cx="160" cy="138" r="26" fill="none" stroke="#d6197a" stroke-width="2"/><path d="M146 138 l10 10 18-20" fill="none" stroke="#d6197a" stroke-width="6" stroke-linecap="round" stroke-linejoin="round"/></g>`)}</div>
      ${line("А ти адекватненька", 1.6, "big", 0.15)}` },
    19: { video: true, html: (b, preview) => `${line("Рандомна афірмація на багатство, щоб ти мене утримувала", 0.3, "sm", 0.12)}
      ${preview ? `<div class="vid" style="--d:3s;display:grid;place-items:center;color:#c592b2;font:500 14px system-ui;text-align:center;padding:20px">тут почнеться відео з афірмацією</div>`
        : `<div class="vid" style="--d:3s"><video src="${b}/m/19.mp4" playsinline preload="auto"></video></div>`}` },
    20: { html: () => `${svg(300, 130, `<g class="pop" style="--d:.2s"><circle cx="80" cy="66" r="30" fill="#ffc83d"/>${Array.from({ length: 8 }, (_, i) => `<rect x="77" y="18" width="6" height="14" rx="3" fill="#ffc83d" transform="rotate(${i * 45} 80 66)"/>`).join("")}</g>
        <g class="pop" style="--d:2.4s"><path d="M236 36 a32 32 0 1 0 22 56 a26 26 0 1 1 -22 -56z" fill="#f1e6ff"/>${star(270, 30, 2.7, 0.6, "#f1e6ff")}</g>`)}
      ${line("Життя бентежне,", 0.6, "", 0.14)}${line("сьогодні ти ХВП, завтра не ХВП,", 1.7, "sm", 0.12)}
      <p class="ly">${words("але завжди ме, а не", 3.4, 0.12)} <span class="w" style="--d:4.2s;position:relative">гав<svg width="70" height="20" viewBox="0 0 70 20" style="position:absolute;left:-6px;top:50%;margin-top:-10px;overflow:visible"><path class="draw" style="--len:80;--d:4.9s;--t:.5s" d="M2 14 L68 6" stroke="#ff3d9a" stroke-width="5" stroke-linecap="round"/></svg></span></p>` },
    21: { spooky: true, html: () => `${Array.from({ length: 6 }, (_, i) => `<div class="bat" style="top:${12 + i * 13}%;--d:${(0.2 + i * 0.5).toFixed(1)}s;--t:${(3.2 + (i % 3) * 0.8).toFixed(1)}s">${bat}</div>`).join("")}
      ${svg(130, 140, `<path class="rise" style="--d:.3s" d="M65 8 C 110 8 120 50 120 90 V132 L104 120 L88 132 L72 120 L58 132 L42 120 L26 132 L10 120 V90 C10 50 20 8 65 8Z" fill="#f4ecf2" opacity=".92"/><ellipse cx="48" cy="64" rx="9" ry="12" fill="#1a0b16"/><ellipse cx="82" cy="64" rx="9" ry="12" fill="#1a0b16"/><ellipse cx="65" cy="94" rx="8" ry="10" fill="#1a0b16"/>`)}
      <p class="ly flick" style="color:#e7d1ff;text-shadow:0 0 24px rgba(160,90,255,.8)">${words("Ужастік сайдай,", 0.8, 0.14)}<br>${words("крімінал меме гавгав", 1.6, 0.14)}</p>` },
    22: { html: () => `<p class="ly">${words("Ти сьогодні прям", 0.3, 0.14)}</p>
      <p class="ly big" style="white-space:nowrap">${[..."ойойойойой"].map((ch, i) => `<span class="w" style="--d:${(1 + i * 0.07).toFixed(2)}s"><span class="wave" style="--d:${(i * 0.08).toFixed(2)}s">${ch}</span></span>`).join("")}</p>
      ${burst(18, 1.6, (i) => (i % 3 ? heartSvg(i % 2 ? "#ff3d9a" : "#ffb3d6", 18) : confetti(i)))}` },
    23: { html: () => {
      // маленькі сердечка злітаються з усіх боків і складаються у велике, а воно б'ється
      const pts = [];
      for (let k = 0; k < 400; k++) {
        const t = (k / 400) * Math.PI * 2;
        const p = [Math.round(110 + 6.2 * 16 * Math.pow(Math.sin(t), 3)), Math.round(92 - 6.2 * (13 * Math.cos(t) - 5 * Math.cos(2 * t) - 2 * Math.cos(3 * t) - Math.cos(4 * t)))];
        if (pts.every(([x, y]) => Math.hypot(x - p[0], y - p[1]) >= 23)) pts.push(p);  // рівний крок, без купок біля вершинок
      }
      const bits = pts.map(([x, y], i) => { const a = i * 2.39996, r = 260 + (i % 4) * 50;
        return `<span class="hb" style="left:${x - 11}px;top:${y - 10}px;--d:${(0.2 + i * 0.06).toFixed(2)}s;--x:${Math.round(Math.cos(a) * r)}px;--y:${Math.round(Math.sin(a) * r)}px;--r:${(i * 47) % 360 - 180}deg">${heartSvg(i % 3 ? "#ff3d9a" : "#ffb3d6", 22)}</span>`; }).join("");
      return `<style>.hb{position:absolute;opacity:0;animation:pbHb 1s cubic-bezier(.2,.8,.3,1) var(--d) both}
@keyframes pbHb{from{opacity:0;transform:translate(var(--x),var(--y)) rotate(var(--r)) scale(.3)}to{opacity:1;transform:none}}
.hbig{position:relative;width:220px;height:200px;animation:pbBeat 1.3s ease-in-out 2.4s infinite}
.hcore{position:absolute;left:50%;top:48%;opacity:0;transform:translate(-50%,-50%) scale(.2);animation:pbHc .9s cubic-bezier(.3,1.5,.5,1) 2.1s forwards;filter:drop-shadow(0 0 24px rgba(255,61,154,.7))}
@keyframes pbHc{to{opacity:1;transform:translate(-50%,-50%) scale(1)}}</style>
      ${floats(10, 3, (i) => heartSvg(i % 2 ? "#ffb3d6" : "#ff7ab8", 14 + (i % 3) * 4))}
      <div class="hbig">${bits}<span class="hcore">${heartSvg("#ff3d9a", 92)}</span></div>
      ${line("Дякую, що ти є", 2.6, "big", 0.18)}`;
    } },
    24: { html: () => `${floats(16, 0.2, (i) => bubble(16 + (i % 5) * 9))}
      <p class="ly">${words("Ти така", 0.4)}</p>
      <p class="ly big" style="font-size:38px;white-space:nowrap">${["ла", "бу", "бу", "бу", "бу", "бу", "шеч", "ка"].map((p, i) => `<span class="w" style="--d:${(1 + i * 0.16).toFixed(2)}s"><span class="wave" style="--d:${(i * 0.1).toFixed(2)}s">${p}</span></span>`).join("")}</p>` },
    25: { html: () => `<div style="display:flex;gap:6px;align-items:center">
        <div style="animation:pbHiL .8s cubic-bezier(.3,1.4,.5,1) .3s both">${svg(90, 120, `<rect x="14" y="44" width="62" height="70" rx="22" fill="#ffd9c7"/>${[0, 1, 2, 3].map((k) => `<rect x="${16 + k * 15}" y="${10 + Math.abs(1.5 - k) * 8}" width="13" height="50" rx="6.5" fill="#ffd9c7"/>`).join("")}<rect x="66" y="60" width="16" height="36" rx="8" fill="#ffd9c7" transform="rotate(-30 74 78)"/>`)}</div>
        <div style="animation:pbHiR .8s cubic-bezier(.3,1.4,.5,1) .3s both;transform:scaleX(-1)">${svg(90, 120, `<rect x="14" y="44" width="62" height="70" rx="22" fill="#e8b89f"/>${[0, 1, 2, 3].map((k) => `<rect x="${16 + k * 15}" y="${10 + Math.abs(1.5 - k) * 8}" width="13" height="50" rx="6.5" fill="#e8b89f"/>`).join("")}<rect x="66" y="60" width="16" height="36" rx="8" fill="#e8b89f" transform="rotate(-30 74 78)"/>`)}</div></div>
      <style>@keyframes pbHiL{from{transform:translateX(-220px) rotate(-20deg)}}@keyframes pbHiR{from{transform:scaleX(-1) translateX(-220px) rotate(-20deg)}to{transform:scaleX(-1)}}</style>
      ${burst(14, 1.05, (i) => (i % 2 ? confetti(i) : `<svg width="18" height="18" viewBox="-14 -14 28 28"><path d="M0 -14 l4 10 10 4 -10 4 -4 10 -4 -10 -10 -4 10 -4z" fill="#ffc83d"/></svg>`))}
      ${line("Прівєт, сєстра", 1.4, "big", 0.18)}` },
    26: { html: () => `${svg(300, 160, ["#ff6b8a", "#ffb35c", "#ffe066", "#7fd88f", "#7fb6ff", "#b78cff"].map((c, i) => `<path class="draw" style="--len:${Math.round(Math.PI * (130 - i * 12))};--d:${(0.2 + i * 0.12).toFixed(2)}s;--t:1.1s" d="M${20 + i * 12} 150 A${130 - i * 12} ${130 - i * 12} 0 0 1 ${280 - i * 12} 150" fill="none" stroke="${c}" stroke-width="11" stroke-linecap="round"/>`).join("")
        + `<g class="pop" style="--d:1.2s"><ellipse cx="34" cy="146" rx="30" ry="16" fill="#fdeaf4"/><ellipse cx="52" cy="136" rx="20" ry="16" fill="#fdeaf4"/></g><g class="pop" style="--d:1.35s"><ellipse cx="266" cy="146" rx="30" ry="16" fill="#fdeaf4"/><ellipse cx="248" cy="136" rx="20" ry="16" fill="#fdeaf4"/></g>`)}
      ${line("У тебе все буде добре, пам'ятай це", 1.5, "", 0.13)}` },
    27: { html: () => `${svg(220, 200, `<g class="beat"><path class="draw" style="--len:620;--d:.2s;--t:1.6s" d="M110 186 C 40 140 6 104 6 62 C 6 28 32 8 62 8 C 84 8 100 20 110 38 C 120 20 136 8 158 8 C 188 8 214 28 214 62 C 214 104 180 140 110 186Z" fill="none" stroke="#ff3d9a" stroke-width="8" stroke-linejoin="round"/><path class="pop" style="--d:1.7s" d="M110 176 C 46 134 16 102 16 64 C 16 34 38 18 62 18 C 84 18 100 32 110 50 C 120 32 136 18 158 18 C 182 18 204 34 204 64 C 204 102 174 134 110 176Z" fill="#ff3d9a" opacity=".85"/></g>`)}
      ${line("Люби себе, бобікуся", 1.9, "big", 0.16)}${floats(8, 2.6)}` },
    28: { html: () => {
      const lines = ["Це останній напис, який я придумав.", "То ж далі написів і анімацій не буде,", "багато часу пройшло з того, як я це писав,", "але ти досі класненька, красива, піздата, неймовірна, ойойой та клас", "і будеш така."];
      let t = 3.4;
      const body = lines.map((l) => { const h = line(l, t, "sm", 0.08); t += l.split(" ").length * 0.08 + 1.5; return h; }).join("");
      return `<svg style="position:absolute;left:0;right:0;bottom:0;width:100%;height:300px" viewBox="0 0 480 300" preserveAspectRatio="xMidYMax meet" aria-hidden="true">${daisy(70, 150, 0.2, 0.85)}${daisy(170, 210, 0.5)}${daisy(300, 180, 0.8, 0.95)}${daisy(410, 140, 1.1, 0.8)}</svg>
        <div style="position:relative;z-index:1;display:flex;flex-direction:column;gap:10px;margin-top:-150px;max-width:420px">${line("Тримай квіточки.", 2.2, "", 0.14)}${body}</div>`;
    } },
    // лише 31 грудня
    31: { html: () => {
      const fw = (x, y, d, c, r = 34) => `<g transform="translate(${x} ${y})"><g class="fw" style="--d:${d}s">${Array.from({ length: 14 }, (_, i) => { const a = (i / 14) * Math.PI * 2; return `<circle cx="${(Math.cos(a) * r).toFixed(1)}" cy="${(Math.sin(a) * r).toFixed(1)}" r="${i % 2 ? 2.6 : 3.4}" fill="${c}"/>`; }).join("")}<circle r="5" fill="#fff"/></g></g>`;
      const bulbs = Array.from({ length: 11 }, (_, i) => { const x = 22 + i * 23.6, y = 30 + Math.sin((i / 10) * Math.PI) * 16;
        return `<line x1="${x}" y1="${y - 3}" x2="${x}" y2="${y + 2}" stroke="#2b1024" stroke-width="3"/><circle class="bulb" style="--d:${(i % 3) * 0.45}s" cx="${x}" cy="${y + 8}" r="6" fill="${["#ffc83d", "#ff3d9a", "#8ff0c8", "#b78cff"][i % 4]}"/>`; }).join("");
      return `<style>.pbs .fw{opacity:0;animation:pbFw 2.4s ease-out var(--d) infinite}
@keyframes pbFw{0%{opacity:1;transform:scale(.05)}55%{opacity:1}100%{opacity:0;transform:scale(1)}}
.pbs .bulb{animation:pbBulb 1.4s ease-in-out var(--d) infinite}@keyframes pbBulb{50%{opacity:.25}}</style>
      ${snow(30)}
      <div class="rise" style="--d:.1s">${svg(280, 230, `<defs><clipPath id="pbWin"><rect x="22" y="22" width="236" height="176" rx="10"/></clipPath><linearGradient id="pbSky" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#0d0a2e"/><stop offset="1" stop-color="#3a1550"/></linearGradient></defs>
        <rect x="10" y="10" width="260" height="200" rx="16" fill="#f3d9e8"/>
        <g clip-path="url(#pbWin)"><rect x="22" y="22" width="236" height="176" fill="url(#pbSky)"/>
          <circle cx="214" cy="56" r="14" fill="#fff4c9"/><circle cx="220" cy="51" r="13" fill="#141036"/>
          ${fw(80, 82, 0.6, "#ffc83d", 44)}${fw(182, 100, 1.4, "#ff3d9a", 50)}${fw(112, 140, 2.1, "#8ff0c8", 36)}${fw(212, 158, 2.8, "#b78cff", 38)}
          <path d="M22 198 V176 h26 v-20 h22 v28 h30 v-38 h24 v38 h28 v-24 h30 v24 h26 v-30 h28 V198Z" fill="#1a0b26"/>
          ${[[34, 182], [58, 164], [112, 172], [136, 158], [168, 182], [196, 180], [238, 184]].map(([x, y], i) => `<rect class="bulb" style="--d:${(i * 0.5) % 2}s" x="${x}" y="${y}" width="6" height="7" fill="#ffd45c"/>`).join("")}</g>
        <rect x="137" y="22" width="6" height="176" fill="#f3d9e8"/><rect x="22" y="107" width="236" height="6" fill="#f3d9e8"/>
        <path d="M6 206 q20 -12 40 -4 q30 -10 60 -2 q40 -12 80 -2 q40 -10 88 2 V214 H6Z" fill="#fff"/>
        <path d="M18 34 Q140 64 262 34" fill="none" stroke="#2b1024" stroke-width="2.5"/>${bulbs}`)}</div>
      ${line("Єбать, ти стримити зібралась?", 0.9, "", 0.12)}
      ${line("31ше, новий рік за вікном скоро,", 2.2, "sm", 0.12)}${line("а ти отако.", 3.1, "sm", 0.14)}
      <p class="hand" style="font-size:40px">${words("Нада відпочивать", 4, 0.2)}</p>`;
    } },
  };

  let styled = false;
  /**
   * Показати напис n (1–28). opts: base — звідки брати файли; song — адреса пісні для №1;
   * preview — у перегляді (без відео); onClose — коли закрили.
   * Закривається ЛИШЕ кліком (перші 1,5 с кліки не рахуються, щоб не закрити випадково).
   */
  function play(n, opts = {}) {
    const base = (opts.base || "/ui").replace(/\/$/, "");
    const s = S[n];
    if (!s) return null;
    if (!styled) {
      const st = document.createElement("style");
      st.textContent = CSS.replaceAll("BASE", base);
      document.head.append(st);
      styled = true;
    }
    document.querySelectorAll(".pbs").forEach((x) => x.remove());
    const root = opts.root || document.body;
    const el = document.createElement("div");
    el.className = "pbs";
    el.setAttribute("role", "dialog");
    el.innerHTML = s.html(base, !!opts.preview) + `<div class="hint">натисни, щоб закрити</div>`;
    if (opts.root) el.style.position = "absolute";
    root.append(el);
    const started = performance.now();
    let media = null, timers = [];

    // звук: пісня на №1, відео на №19. Якщо вікно не дає грати зі звуком саме — кнопка «Увімкнути звук»
    const tryPlay = (m) => m.play().catch((e) => {
      // пісня не завантажилась (немає інтернету тощо) — просто без звуку
      if (!e || e.name !== "NotAllowedError" || el.querySelector(".sound")) return;
      const b = document.createElement("button");
      b.className = "sound"; b.textContent = "🔊 Увімкнути звук";
      b.onclick = (e) => { e.stopPropagation(); m.muted = false; m.play().catch(() => {}); b.remove(); };
      el.append(b);
      m.muted = true; m.play().catch(() => {});
    });
    if (s.song && opts.song) {
      media = new Audio(opts.song);
      media.volume = 0;
      tryPlay(media);
      // тихий старт: гучність наростає за 3 секунди
      const fade = setInterval(() => { media.volume = Math.min(0.7, media.volume + 0.05); if (media.volume >= 0.7) clearInterval(fade); }, 200);
      timers.push(() => clearInterval(fade));
    }
    if (s.video) {
      const v = el.querySelector("video");
      if (v) { media = v; timers.push(((id) => () => clearTimeout(id))(setTimeout(() => tryPlay(v), 3200))); }
    }
    if (s.counter) {
      const c = el.querySelector("[data-count]"), t0 = performance.now() + 500;
      let raf = 0;
      const tick = (now) => {
        const k = Math.min(1, Math.max(0, (now - t0) / 2600));
        c.textContent = Math.round(1 + (1 - Math.pow(1 - k, 3)) * 99998).toLocaleString("uk-UA");
        if (k < 1) raf = requestAnimationFrame(tick); else c.textContent = "∞";
      };
      raf = requestAnimationFrame(tick);
      timers.push(() => cancelAnimationFrame(raf));
    }
    const close = () => {
      if (performance.now() - started < 1500 || el.classList.contains("out")) return;
      timers.forEach((f) => f());
      if (media) {
        // звук стихає, а не обривається
        const m = media, step = setInterval(() => { m.volume = Math.max(0, m.volume - 0.1); if (m.volume <= 0) { clearInterval(step); m.pause(); } }, 50);
      }
      el.classList.add("out");
      setTimeout(() => { el.remove(); if (opts.onClose) opts.onClose(n); }, 600);
    };
    el.addEventListener("click", close);
    return { close, el };
  }

  return { play, count: 28 };
})();
