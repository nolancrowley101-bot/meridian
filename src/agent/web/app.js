"use strict";
(() => {
/* Meridian on a phone. It talks only to the computer that served this page. Every request and answer is sealed with the
   key this phone got when it was connected (ChaCha20-Poly1305, RFC 8439). It is written out here because browsers keep
   their own encryption from pages on a home network, which have no certificate. */

// ---- sealing ----
const utf = new TextEncoder(), text = new TextDecoder();
const rnd = n => crypto.getRandomValues(new Uint8Array(n));
const join = (...a) => { const o = new Uint8Array(a.reduce((n, b) => n + b.length, 0)); let i = 0; for (const b of a) { o.set(b, i); i += b.length; } return o; };
const unhex = s => Uint8Array.from(s.match(/../g) || [], h => parseInt(h, 16));
const un64 = s => Uint8Array.from(atob(s), c => c.charCodeAt(0));
const to64 = b => { let s = ""; for (let i = 0; i < b.length; i += 32768) s += String.fromCharCode(...b.subarray(i, i + 32768)); return btoa(s); };
const word = (b, i) => (b[i] | b[i + 1] << 8 | b[i + 2] << 16 | b[i + 3] << 24) >>> 0;
function chacha(key, nonce, count, data) {
  const s = new Uint32Array(16), x = new Uint32Array(16), out = new Uint8Array(data.length), k8 = new Uint8Array(x.buffer);
  s.set([0x61707865, 0x3320646e, 0x79622d32, 0x6b206574]); for (let i = 0; i < 8; i++) s[4 + i] = word(key, i * 4); s[12] = count; for (let i = 0; i < 3; i++) s[13 + i] = word(nonce, i * 4);
  const q = (a, b, c, d) => {
    let t; x[a] += x[b]; t = x[d] ^ x[a]; x[d] = t << 16 | t >>> 16; x[c] += x[d]; t = x[b] ^ x[c]; x[b] = t << 12 | t >>> 20;
    x[a] += x[b]; t = x[d] ^ x[a]; x[d] = t << 8 | t >>> 24; x[c] += x[d]; t = x[b] ^ x[c]; x[b] = t << 7 | t >>> 25;
  };
  for (let o = 0; o < data.length; o += 64) {
    x.set(s); for (let r = 0; r < 10; r++) { q(0, 4, 8, 12); q(1, 5, 9, 13); q(2, 6, 10, 14); q(3, 7, 11, 15); q(0, 5, 10, 15); q(1, 6, 11, 12); q(2, 7, 8, 13); q(3, 4, 9, 14); }
    for (let i = 0; i < 16; i++) x[i] += s[i]; const n = Math.min(64, data.length - o); for (let i = 0; i < n; i++) out[o + i] = data[o + i] ^ k8[i]; s[12]++;
  }
  return out;
}
function poly(key, parts) {
  // 16-byte blocks as whole numbers, modulo 2^130 - 5
  const num = (b, i, n) => { let v = 0n; for (let j = i + n - 1; j >= i; j--) v = v << 8n | BigInt(b[j]); return v; };
  const P = (1n << 130n) - 5n, r = num(key, 0, 16) & 0x0ffffffc0ffffffc0ffffffc0fffffffn, s = num(key, 16, 16), top = 1n << 128n; let a = 0n;
  for (const m of parts) { const v = new DataView(m.buffer, m.byteOffset, m.length); let i = 0; for (; i + 16 <= m.length; i += 16) a = (a + (v.getBigUint64(i + 8, true) << 64n | v.getBigUint64(i, true) | top)) * r % P; if (i < m.length) a = (a + (num(m, i, m.length - i) | top)) * r % P; }
  a = (a + s) & (top - 1n); const o = new Uint8Array(16); for (let i = 0; i < 16; i++) { o[i] = Number(a & 255n); a >>= 8n; } return o;
}
function tag(key, nonce, aad, ct) { const l = new DataView(new ArrayBuffer(16)); l.setUint32(0, aad.length, true); l.setUint32(8, ct.length, true); return poly(chacha(key, nonce, 0, new Uint8Array(32)), [aad, ct, new Uint8Array(l.buffer)]); }
function seal(key, aad, t) { const n = rnd(12), ct = chacha(key, n, 1, t); return join(n, ct, tag(key, n, aad, ct)); }
function unseal(key, aad, b) { if (b.length < 28) return null; const n = b.slice(0, 12), ct = b.slice(12, -16), a = tag(key, n, aad, ct), g = b.slice(-16); let d = 0; for (let i = 0; i < 16; i++) d |= a[i] ^ g[i]; return d ? null : chacha(key, n, 1, ct); }

// ---- talking to the computer ----
const LETTERS = "0123456789ABCDEFGHJKMNPQRSTVWXYZ"; let me = null, epoch = new Uint8Array(8), about = {}, offline = false;
class Gone extends Error {}
const keep = m => { me = m; try { m ? localStorage.setItem("meridian", JSON.stringify(m)) : localStorage.removeItem("meridian"); } catch {} share(); };
/** The service worker needs the key, too, to open this computer at a new address. */
const share = async () => { try { const c = await caches.open("me"); me ? await c.put("/me", new Response(JSON.stringify(me))) : await c.delete("/me"); } catch {} };
async function post(path, make, signal) {
  for (let i = 0; i < 3; i++) {
    const body = make(), r = await fetch(path, { method: "POST", body, signal, cache: "no-store", credentials: "omit" });
    if (r.status === 409) { const e = unhex(await r.text()); if (e.length !== 8) break; epoch = e; continue; }
    if (r.status === 401) throw new Gone("This phone is not connected to that computer any more.");
    if (r.status === 403) throw new Error("That code is not valid any more. Codes work only while they are on the screen."); if (!r.ok) throw new Error("The computer could not answer."); return [body, new Uint8Array(await r.arrayBuffer())];
  }
  throw new Error("The computer could not answer.");
}
async function call(q, signal) {
  const key = un64(me.key), id = unhex(me.id); const [body, b] = await post("/api", () => join(id, epoch, seal(key, join(utf.encode(">"), epoch), utf.encode(JSON.stringify(q)))), signal);
  const t = unseal(key, join(utf.encode("<"), body.subarray(16, 28)), b); if (!t) throw new Error("The answer did not come from your computer."); const j = JSON.parse(text.decode(t)); if (j.error) throw new Error(j.error); return j;
}
async function pair(code) {
  const old = code.trim().match(/^k=([A-Za-z0-9+/=]{40,})$/); if (old) { const j = JSON.parse(atob(old[1])); if (/^[0-9a-f]{16}$/.test(j.id) && un64(j.key).length === 32) { keep({ id: j.id, key: j.key, host: String(j.host || "") }); try { await call({ op: "hello" }); } catch (e) { keep(null); throw e; } return; } }
  const c = code.toUpperCase().replace(/O/g, "0").replace(/[IL]/g, "1").replace(/[^0-9A-Z]/g, ""); if (c.length !== 16 || [...c].some(x => !LETTERS.includes(x))) throw new Error("The code has 16 letters and numbers.");
  const k = new Uint8Array(32); for (let h = 0; h < 2; h++) { let v = 0n; for (const x of c.slice(h * 8, h * 8 + 8)) v = v << 5n | BigInt(LETTERS.indexOf(x)); for (let i = 4; i >= 0; i--) { k[h * 5 + i] = Number(v & 255n); v >>= 8n; } } k.set(utf.encode("meridian phone pairing"), 10);
  const u = navigator.userAgent, name = /iPhone/.test(u) ? "iPhone" : /iPad/.test(u) ? "iPad" : /Android/.test(u) ? ((u.match(/Android[^;)]*; ([^;)]+)/) || [])[1] || "Android phone").replace(/^K$/, "Android phone") : "Web browser";
  const [body, b] = await post("/pair", () => join(epoch, seal(k, join(utf.encode("pair"), epoch), utf.encode(JSON.stringify({ name }))))); const t = unseal(k, join(utf.encode("paired"), body.subarray(8, 20)), b); if (!t) throw new Error("The answer did not come from your computer."); const j = JSON.parse(text.decode(t)); keep({ id: j.id, key: j.key, host: j.host });
}

// ---- small helpers ----
const ICONS = { back: "M14.5 5L8 12L14.5 19", plus: "M12 5V19M5 12H19", send: "M12 19V5M6 11L12 5L18 11", stop: "M8 8H16V16H8Z", menu: "M5 7H19M5 12H19M5 17H19", photo: "M4 7.5H8L9.5 5H14.5L16 7.5H20V18.5H4ZM12 16A3.2 3.2 0 1 0 12 9.6A3.2 3.2 0 1 0 12 16", x: "M7 7L17 17M17 7L7 17", done: "M5 12.5L10 17.5L19 7.5", failed: "M7 7L17 17M17 7L7 17", denied: "M7 7L17 17M17 7L7 17", stopped: "M8 8H16V16H8Z", down: "M6 9.5L12 15.5L18 9.5", again: "M19 12A7 7 0 1 1 16.5 6.6M16.8 3V7H12.8", files: "M4 6H10L12 8.5H20V18.5H4Z", file: "M7 4H14L18 8V20H7ZM14 4V8H18", mic: "M12 4A2.5 2.5 0 0 1 14.5 6.5V11A2.5 2.5 0 0 1 9.5 11V6.5A2.5 2.5 0 0 1 12 4ZM6.5 11A5.5 5.5 0 0 0 17.5 11M12 16.5V20" };
function el(tag, props, ...kids) { const n = document.createElement(tag); for (const [k, v] of Object.entries(props || {})) { if (k.startsWith("on")) n.addEventListener(k.slice(2), v); else if (k === "class") n.className = v; else if (k in n && k !== "list") n[k] = v; else n.setAttribute(k, v); } n.append(...kids.flat().filter(k => k != null && k !== false)); return n; }
function icon(n) { const s = document.createElementNS("http://www.w3.org/2000/svg", "svg"), p = document.createElementNS("http://www.w3.org/2000/svg", "path"); s.setAttribute("viewBox", "0 0 24 24"); s.setAttribute("aria-hidden", "true"); p.setAttribute("d", ICONS[n]); s.append(p); return s; }
const btn = (label, f, c = "") => el("button", { type: "button", class: "btn " + c, onclick: f }, label), ib = (n, label, f) => el("button", { type: "button", class: "ib", "aria-label": label, title: label, onclick: f }, icon(n));
let hush; function toast(t) { const n = document.getElementById("toast"); n.textContent = t; n.classList.add("on"); clearTimeout(hush); hush = setTimeout(() => n.classList.remove("on"), 4000); }
/** Do something on the computer, with the button out of action until it answers. */
async function act(q, b) { if (b) b.disabled = true; try { return await call(q); } catch (e) { if (e instanceof Gone) lost(); else toast(e instanceof TypeError ? "Your computer cannot be reached." : e.message); } finally { if (b) b.disabled = false; } }
const when = t => { const d = Date.now() / 1000 - t; if (d < 60) return "just now"; if (d < 3600) return Math.floor(d / 60) + " min ago"; const x = new Date(t * 1000); return x.toDateString() === new Date().toDateString() ? x.toLocaleTimeString([], { hour: "numeric", minute: "2-digit" }) : x.toLocaleDateString([], { day: "numeric", month: "short" }); };
/** Markdown, as far as agents use it. Everything becomes text nodes, so nothing an agent writes can turn into page code. */
function inline(s, into) {
  const re = /`([^`]+)`|\*\*([^*]+)\*\*|\*([^*\s][^*]*)\*|\[([^\]]+)\]\((https?:\/\/[^\s)]+)\)|(https?:\/\/[^\s<>)\]]*[^\s<>)\].,;:!?])/g; let at = 0, m;
  while ((m = re.exec(s))) { into.append(s.slice(at, m.index)); at = re.lastIndex; const link = (h, t) => el("a", { href: h, target: "_blank", rel: "noopener noreferrer" }, t); into.append(m[1] ? el("code", {}, m[1]) : m[2] ? el("b", {}, m[2]) : m[3] ? el("i", {}, m[3]) : m[4] ? link(m[5], m[4]) : link(m[6], m[6])); } into.append(s.slice(at)); return into;
}
function markdown(t) {
  const o = el("div", { class: "say" }), l = t.split("\n"); let i = 0;
  while (i < l.length) {
    const s = l[i]; let m; if (!s.trim()) { i++; continue; }
    if (s.trimStart().startsWith("```")) { const c = []; i++; while (i < l.length && !l[i].trimStart().startsWith("```")) c.push(l[i++]); i++; o.append(el("pre", {}, el("code", {}, c.join("\n")))); continue; }
    if ((m = s.match(/^#{1,6}\s+(.*)/))) { o.append(inline(m[1], el("h3"))); i++; continue; }
    if (s.includes("|") && /^[\s|:-]+$/.test(l[i + 1] || "") && (l[i + 1] || "").includes("-")) { const cells = r => r.trim().replace(/^\||\|$/g, "").split("|").map(c => c.trim()); const t = el("table", {}, el("tr", {}, cells(s).map(c => inline(c, el("th"))))); i += 2; while (i < l.length && l[i].includes("|")) t.append(el("tr", {}, cells(l[i++]).map(c => inline(c, el("td"))))); o.append(el("div", { class: "scroll" }, t)); continue; }
    if (/^\s*([-*•]|\d+[.)])\s+/.test(s)) { const n = /^\s*\d/.test(s), u = el(n ? "ol" : "ul", n ? { start: parseInt(s, 10) || 1 } : {}); while (i < l.length && (m = l[i].match(/^\s*(?:[-*•]|\d+[.)])\s+(.*)/))) { u.append(inline(m[1], el("li"))); i++; } o.append(u); continue; }
    const p = []; while (i < l.length && l[i].trim() && !/^\s*(```|#{1,6}\s|[-*•]\s|\d+[.)]\s)/.test(l[i])) p.push(l[i++]); if (!p.length) p.push(l[i++]); o.append(inline(p.join("\n"), el("p")));
  }
  return o;
}

// ---- pages ----
const app = document.getElementById("app"); let stop = new AbortController(), here = "";
/** Ask again and again for news, until the page changes. */
async function follow(id, f) {
  const c = stop; let since = 0, wait = 500;
  while (!c.signal.aborted) {
    try { const j = await call({ op: "watch", id, since }, c.signal); if (c.signal.aborted) return; wait = 500; line(false); if (j.gone) { toast("That task was deleted."); location.hash = "#/"; return; } if (j.v !== since) { since = j.v; f(j); } }
    catch (e) { if (c.signal.aborted) return; if (e instanceof Gone) return lost(); line(true); await new Promise(r => setTimeout(r, wait)); wait = Math.min(wait * 2, 8000); }
  }
}
function line(off) { if (off === offline) return; offline = off; const o = document.querySelector(".offline"); if (o) o.remove(); if (off) app.prepend(el("div", { class: "offline" }, "Your computer cannot be reached. Trying again…")); }
function page(...n) { stop.abort(); stop = new AbortController(); offline = false; app.replaceChildren(...n); }
function lost() { keep(null); start("This phone is no longer connected. Scan a new code to connect it again."); }

function start(why) {
  const f = el("input", { type: "text", placeholder: "XXXX-XXXX-XXXX-XXXX", autocomplete: "off", autocapitalize: "characters", spellcheck: false, "aria-label": "Code from your computer", maxLength: 400 }), err = el("p", { class: "err", role: "alert" }, why || ""), b = btn("Connect", go, "go");
  async function go() { b.disabled = true; err.textContent = ""; try { await pair(f.value); location.hash = "#/"; route(); } catch (e) { err.textContent = e instanceof TypeError ? "Your computer cannot be reached." : e.message; b.disabled = false; } }
  f.addEventListener("keydown", e => { if (e.key === "Enter") go(); });
  page(el("div", { class: "pair" }, el("img", { src: "/icon.png", alt: "" }), el("h2", {}, "Connect this phone"), el("p", {}, "On your computer, open Settings, then Phone, and scan the code there with your camera. Or type the code here."), f, b, err));
}

function list() {
  const main = el("div", { class: "main" }), h = el("h1", {}, "Agents", el("small", {}, me.host || "Your computer")), all = btn("Stop All Agents", () => act({ op: "stop_all" }, all), "bad"), w = writer("What should your agent do?", async (t, pics, b) => { const j = await act({ op: "new", text: t, pictures: pics, files: files.checked ? "home" : "none", team: team.checked }, b); if (j) location.hash = "#/t/" + j.id + (team.checked ? "/board" : ""); return !!j; });
  const files = el("input", { type: "checkbox", checked: about.files !== "none" }); const team = el("input", { type: "checkbox" }); w.node.prepend(el("label", { class: "check" }, files, "May use my files (changes wait for my OK)"), el("label", { class: "check" }, team, "Let a team of agents share the job"));
  page(el("div", { class: "top" }, h, ib("again", "Routines", () => location.hash = "#/again"), ib("files", "Files and clipboard", () => location.hash = "#/files"), ib("menu", "This phone", () => location.hash = "#/me")), main, w.node);
  follow("", j => {
    const v = j.tasks.filter(t => !t.lead).map(t => t.needs ? { ...t, status: "asking" } : t).sort((a, b) => b.updated - a.updated), is = s => v.filter(t => t.status === s), rest = v.filter(t => t.status !== "asking" && t.status !== "working"); const y = main.scrollTop; main.replaceChildren();
    const row = t => el("button", { type: "button", class: "task" + (t.status === "asking" ? " asks" : ""), onclick: () => location.hash = "#/t/" + t.id + (t.team ? "/board" : "") }, el("i", { class: "dot " + (t.status === "done" && !t.seen ? "new" : t.status) }), el("div", {}, el("b", {}, t.title || "Task"), el("span", {}, t.status === "asking" ? t.note || "Needs you" : t.status === "working" ? t.note || "Working" : [t.note, t.changes ? `${t.changes} change${t.changes === 1 ? "" : "s"} to review` : "", when(t.updated)].filter(Boolean).join(" · "))));
    for (const [n, a] of [["Needs you", is("asking")], ["Working", is("working")], ["Earlier", rest]]) if (a.length) main.append(el("div", { class: "sec" }, n), ...a.map(row)); if (is("asking").length + is("working").length) main.append(el("div", { class: "row" }, all));
    if (!v.length) main.append(el("div", { class: "empty" }, el("img", { src: "/icon.png", alt: "" }), el("h2", {}, "Nothing yet"), el("p", {}, "Write below what you need. Your agent starts on your computer right away."))); main.scrollTop = y; document.title = (is("asking").length ? "(!) " : "") + "Meridian";
  });
}

/** The place to write in: grows with the text, takes photos. `f` gets text and pictures and says whether they arrived. */
function writer(hint, f) {
  let pics = []; const shots = el("div", { class: "shots" }), t = el("textarea", { rows: 1, placeholder: hint, "aria-label": hint }), pick = el("input", { type: "file", accept: "image/*", hidden: true });
  const size = () => { t.style.height = "auto"; t.style.height = Math.min(t.scrollHeight + 2, innerHeight * .4) + "px"; send.disabled = !t.value.trim() && !pics.length; };
  const draw = () => { shots.replaceChildren(...pics.map((p, i) => el("button", { type: "button", "aria-label": "Remove picture", onclick: () => { pics.splice(i, 1); draw(); } }, el("img", { src: p.url, alt: "" }), el("i", {}, icon("x"))))); shots.hidden = !pics.length; size(); };
  const send = el("button", { type: "button", class: "send", "aria-label": "Send", onclick: async () => { const v = t.value.trim() || "Look at this picture and help me with it."; if (await f(v, pics.map(p => p.data), send)) { t.value = ""; pics = []; draw(); } size(); } }, icon("send"));
  pick.addEventListener("change", async () => { const x = pick.files[0]; pick.value = ""; if (!x || pics.length >= 4) return; try { const m = await createImageBitmap(x), k = Math.min(1, 1568 / Math.max(m.width, m.height)), c = el("canvas", { width: Math.round(m.width * k), height: Math.round(m.height * k) }); c.getContext("2d").drawImage(m, 0, 0, c.width, c.height); const url = c.toDataURL("image/jpeg", .85); pics.push({ url, data: url.split(",")[1] }); draw(); } catch { toast("That picture could not be read."); } });
  t.addEventListener("input", size); const extra = el("span", { hidden: true }); draw(); return { node: el("div", { class: "write" }, shots, el("div", { class: "line" }, ib("photo", "Add a photo", () => pick.click()), pick, t, mic(t, size), extra, send)), extra, text: t };
}

/** Speak instead of typing. The sound goes to the computer, sealed like everything else, and comes back as text. Browsers
    allow the microphone only on addresses with a certificate; elsewhere the phone's keyboard has a microphone, too. */
function mic(t, done) {
  if (!isSecureContext || !navigator.mediaDevices || !window.MediaRecorder || !about.voice) return null; let rec = null, limit;
  const b = ib("mic", "Speak", async () => {
    if (rec) return rec.stop(); let s; try { s = await navigator.mediaDevices.getUserMedia({ audio: { channelCount: 1, noiseSuppression: true, echoCancellation: true } }); } catch { return toast("This page may not use the microphone. Allow it in your browser's settings."); }
    const parts = []; rec = new MediaRecorder(s); rec.addEventListener("dataavailable", e => parts.push(e.data)); b.classList.add("rec"); b.setAttribute("aria-label", "Stop and turn into text"); limit = setTimeout(() => rec && rec.stop(), 180000);
    rec.addEventListener("stop", async () => {
      clearTimeout(limit); s.getTracks().forEach(x => x.stop()); const type = rec.mimeType; rec = null; b.classList.remove("rec"); b.setAttribute("aria-label", "Speak"); b.disabled = true; const hint = t.placeholder; t.placeholder = "Turning it into words…";
      try {
        const c = new AudioContext(), a = await c.decodeAudioData(await new Blob(parts, { type }).arrayBuffer()); c.close(); const o = new OfflineAudioContext(1, Math.max(1, Math.ceil(a.duration * 16000)), 16000), n = o.createBufferSource(); n.buffer = a; n.connect(o.destination); n.start(); const f = (await o.startRendering()).getChannelData(0), p = new Int16Array(f.length); for (let i = 0; i < f.length; i++) p[i] = Math.max(-1, Math.min(1, f[i])) * 32767;
        const j = await act({ op: "hear", data: to64(new Uint8Array(p.buffer)) }); if (j) { t.value = (t.value.trim() + " " + j.text).trim(); }
      } catch { toast("The recording could not be read."); } t.placeholder = hint; b.disabled = false; done();
    }); rec.start();
  }); return b;
}

const bytes = n => n < 1000 ? n + " bytes" : n < 1e6 ? Math.round(n / 1e3) + " KB" : n < 1e9 ? (n / 1e6).toFixed(1) + " MB" : (n / 1e9).toFixed(2) + " GB";
/** Files both ways, and the clipboard. */
function files(at) {
  const dir = decodeURIComponent(at || ""), main = el("div", { class: "main" }), pick = el("input", { type: "file", multiple: true, hidden: true }), sent = el("div"), mineOwn = el("div"), clip = el("textarea", { rows: 2, placeholder: "Text", "aria-label": "Text for the clipboard" }), c = stop;
  const load = async (f, b) => { // piece by piece, so that a big file does not have to fit in one answer
    const l = b.querySelector("em"), had = l.textContent; b.disabled = true; try { const parts = []; let n = 0, size = 1; while (n < size) { const j = await call({ op: "get", ...f, at: n }); size = j.size; const d = un64(j.data); if (!d.length) break; parts.push(d); n += d.length; l.textContent = Math.floor(n * 100 / size) + " %"; } const u = URL.createObjectURL(new Blob(parts)), a = el("a", { href: u, download: f.name }); document.body.append(a); a.click(); a.remove(); setTimeout(() => URL.revokeObjectURL(u), 60000); } catch (e) { if (e instanceof Gone) return lost(); toast(e.message); } l.textContent = had; b.disabled = false;
  };
  const row = (n, note, f, i = "file") => el("button", { type: "button", class: "task item", onclick: e => f(e.currentTarget) }, icon(i), el("div", {}, el("b", {}, n), el("em", {}, note)));
  pick.addEventListener("change", async () => {
    const l = [...pick.files]; pick.value = ""; up.disabled = true; let good = 0;
    for (const f of l) { const id = [...rnd(6)].map(x => x.toString(16).padStart(2, "0")).join(""); let n = 0; try { do { const d = new Uint8Array(await f.slice(n, n + 3145728).arrayBuffer()), end = n + d.length >= f.size; await call({ op: "put", id, name: f.name, at: n, data: to64(d), end }); n += d.length; up.textContent = `${f.name}: ${f.size ? Math.floor(n * 100 / f.size) : 100} %`; } while (n < f.size); good++; } catch (e) { if (e instanceof Gone) return lost(); toast(e instanceof TypeError ? "The connection was lost. Send the file again." : e.message); } }
    up.textContent = "Send Files to the Computer"; up.disabled = false; if (good) toast(good === 1 ? "It is in the Downloads folder." : `${good} files are in the Downloads folder.`);
  });
  const up = btn("Send Files to the Computer", () => pick.click(), "go"); page(el("div", { class: "top" }, ib("back", "Back", () => location.hash = dir ? "#/files/" + encodeURIComponent(dir.split("/").slice(0, -1).join("/")) : "#/"), el("h1", {}, dir ? dir.split("/").pop() : "Files", el("small", {}, me.host || "Your computer"))), main);
  if (!dir) {
    main.append(el("div", { class: "sheet" }, up, pick), sent);
    if (about.clip) main.append(el("div", { class: "sheet" }, el("h2", {}, "Clipboard"), clip, el("div", { class: "row" }, btn("Get from Computer", async e => { const j = await act({ op: "clip_get" }, e.target); if (!j) return; clip.value = j.text; try { await navigator.clipboard.writeText(j.text); toast("Copied. You can paste it on this phone."); } catch { clip.select(); } }), btn("Put on Computer", async e => { if (!clip.value) { try { clip.value = await navigator.clipboard.readText(); } catch {} } if (!clip.value) return toast("Write or paste the text first."); if (await act({ op: "clip_set", text: clip.value }, e.target)) toast("You can paste it on the computer now."); }, "go"))));
    act({ op: "files_list" }).then(j => { if (!j || c.signal.aborted) return; sent.replaceChildren(el("div", { class: "sec" }, "From your computer"), ...(j.sent.length ? j.sent.map(f => row(f.name, `${bytes(f.size)} · ${when(f.at)}`, b => load({ id: f.id, name: f.name }, b))) : [el("p", { class: "dim small" }, "On the computer, click a file with the right button and choose Send to Phone.")])); });
  }
  main.append(mineOwn); if (about.browse) act({ op: "files_list", dir }).then(j => { if (!j || c.signal.aborted) return; const p = n => dir ? dir + "/" + n : n; mineOwn.replaceChildren(...(dir ? [] : [el("div", { class: "sec" }, "All my files")]), ...j.list.map(f => f.dir ? row(f.name, "Folder", () => location.hash = "#/files/" + encodeURIComponent(p(f.name)), "files") : row(f.name, `${bytes(f.size)} · ${when(f.at)}`, b => load({ path: p(f.name), name: f.name }, b)))); if (!j.list.length) mineOwn.append(el("p", { class: "dim small" }, "This folder is empty.")); if (j.more) mineOwn.append(el("p", { class: "dim small" }, "There are more files than can be shown here.")); });
}

/** Notifications while the page is closed. They need an address with a certificate, and on an iPhone the page has to be on
    the Home Screen first; that is Apple's rule. */
async function bell(on) {
  if (!on) { try { const g = await navigator.serviceWorker.getRegistration(), s = g && await g.pushManager.getSubscription(); if (s) await s.unsubscribe(); } catch {} return !!await act({ op: "push", sub: null }); }
  if (await Notification.requestPermission() !== "granted") { toast("Notifications are blocked for this page in your browser's settings."); return false; }
  try { await navigator.serviceWorker.register("/sw.js"); const g = await navigator.serviceWorker.ready, k = un64(about.pushkey.replace(/-/g, "+").replace(/_/g, "/")); const old = await g.pushManager.getSubscription(); if (old) await old.unsubscribe(); const s = (await g.pushManager.subscribe({ userVisibleOnly: true, applicationServerKey: k })).toJSON(); await share(); return !!await act({ op: "push", sub: { endpoint: s.endpoint, p256dh: s.keys.p256dh, auth: s.keys.auth, at: location.origin } }); } catch (e) { toast("Notifications could not be turned on: " + e.message); return false; }
}

const open = new Set(), pictures = new Map();
function picture(id, name) { const k = id + "/" + name, i = el("img", { alt: "Picture you sent" }); if (!pictures.has(k)) pictures.set(k, call({ op: "picture", id, name }).then(j => `data:${j.type};base64,${j.image}`)); pictures.get(k).then(u => i.src = u, () => { pictures.delete(k); i.remove(); }); return i; }
function item(id, i) {
  const key = id + ":" + i.i, flip = (b, body) => { const on = !open.has(key); on ? open.add(key) : open.delete(key); b.setAttribute("aria-expanded", on); body.hidden = !on; };
  switch (i.k) {
    case "user": return el("div", { class: "msg me" }, el("div", { class: "bub" }, i.text), (i.pics || []).map(p => picture(id, p)), i.unseen && el("span", { class: "dim small" }, "Not sent: this model is set up without pictures."));
    case "say": { const m = markdown(i.text); m.classList.add("msg"); return m; }
    case "note": { const d = el("div", { hidden: !open.has(key) }, i.text), b = el("button", { type: "button", "aria-expanded": open.has(key), onclick: () => flip(b, d) }, icon("down"), "Thinking"); return el("div", { class: "msg think" }, b, d); }
    case "act": {
      if (i.ask) return question(id, i.ask); const t = [i.detail && i.detail !== i.title ? i.detail : "", i.out].filter(Boolean).join("\n\n"), d = el("pre", { hidden: !open.has(key) || !t }, t), st = i.state === "running" ? el("i", { class: "spin" }) : el("i", { class: i.state }, icon(ICONS[i.state] ? i.state : "done"));
      const b = el("button", { type: "button", "aria-expanded": open.has(key), onclick: () => t && flip(b, d) }, st, el("span", {}, i.title || i.tool)); return el("div", { class: "step" }, b, d);
    }
    case "error": return el("div", { class: "msg err" }, i.text); default: return el("div", { class: "msg info" }, i.text || "");
  }
}
function question(id, a) {
  const say = (answer, t) => async e => { const n = box.querySelectorAll("button"); n.forEach(b => b.disabled = true); if (!await act({ op: "answer", id, ask: a.id, answer, text: t ?? "" })) n.forEach(b => b.disabled = false); }; const box = el("div", { class: "ask" }, el("h2", {}, a.what));
  if (a.question) { const f = el("input", { type: "text", placeholder: "Your answer", "aria-label": "Your answer" }), go = () => f.value.trim() && say("text", f.value.trim())(); f.addEventListener("keydown", e => { if (e.key === "Enter") go(); }); box.append(el("div", { class: "row" }, (a.options || []).map(o => btn(o, say("text", o))), f, btn("Answer", go, "go"))); }
  else { if (a.detail) box.append(el("pre", {}, a.detail)); box.append(el("div", { class: "row" }, btn("Allow Once", say("once"), "go"), a.covers && btn("Allow for This Task", say("always")), btn("Don't Allow", say("no"), "bad"))); if (a.covers) box.append(el("p", { class: "dim small" }, `“Allow for This Task” covers ${a.covers}.`)); } return box;
}

function task(id, tab) {
  const h = el("h1", {}, "…"), set = t => () => location.replace(`#/t/${id}${t ? "/" + t : ""}`), tabs = el("div", { class: "tabs", role: "tablist" }); let up = "#/", kind;
  const show = (m, n) => { const k = m.team ? "team" : m.lead ? "part" : "one"; if (k !== kind) { kind = k; up = m.lead ? `#/t/${m.lead}/board` : "#/"; const T = [["", "Conversation"], ["changes", "Changes"], ["screen", "Screen"]]; if (m.team) T.unshift(["board", "Board"]); if (m.lead) T.splice(1, 1); tabs.replaceChildren(...T.map(([k, n]) => el("button", { type: "button", role: "tab", "aria-selected": k === tab, class: k === tab ? "on" : "", onclick: set(k), "data-tab": k }, n))); } const c = tabs.querySelector("[data-tab=changes]"); if (c) c.textContent = n ? `Changes (${n})` : "Changes"; }; show({ team: tab === "board" }, 0);
  const top = [el("div", { class: "top" }, ib("back", "Back", () => location.hash = up), h), tabs]; const head = m => { h.replaceChildren(m.title || "Task", el("small", {}, m.model || "")); show(m, m.changes); document.title = (m.status === "asking" ? "(!) " : "") + (m.title || "Meridian"); };
  if (tab === "board") return board(id, top, head); if (tab === "changes") return changes(id, top, head); if (tab === "screen") return screen(id, top, head);
  const log = el("div"), busy = el("div", { class: "busy", hidden: true }), main = el("div", { class: "main" }, log, busy), nodes = [], w = writer("Write to your agent", async (t, pics, b) => { const ok = !!await act({ op: "say", id, text: t, pictures: pics }, b); if (ok) main.scrollTop = 1e9; return ok; });
  const halt = el("button", { type: "button", class: "send stop", "aria-label": "Stop this agent", onclick: () => act({ op: "stop", id }, halt) }, icon("stop")); w.extra.append(halt); page(...top, main, w.node); let first = true, seen = false;
  follow(id, j => {
    const low = first || main.scrollHeight - main.scrollTop - main.clientHeight < 90; head(j.task);
    for (const i of j.items) { const n = item(id, i); if (nodes[i.i]) nodes[i.i].replaceWith(n); else { while (nodes.length < i.i) { const e = el("div"); nodes.push(e); log.append(e); } log.append(n); } nodes[i.i] = n; } while (nodes.length > j.len) nodes.pop().remove();
    const on = j.task.status === "working" || j.task.status === "asking"; w.extra.hidden = !on; busy.hidden = false; busy.replaceChildren(...(j.task.status === "working" ? [el("i", { class: "spin" }), j.task.note || "Working"] : j.task.status === "paused" ? [j.task.note || "Paused", btn("Go On", e => act({ op: "retry", id }, e.target))] : [])); if (j.task.by) w.node.hidden = true;
    if (low) main.scrollTop = 1e9; if (first) requestAnimationFrame(() => main.scrollTop = 1e9); first = false; if (!on && !seen && !j.task.seen) { seen = true; act({ op: "set", id, seen: true }); } if (j.task.status === "asking" && navigator.vibrate) navigator.vibrate(40);
  });
}

/** The cards of a team. A tap opens the agent that works on a card; the button at its side shows what can be done with it. */
function board(id, top, head) {
  const main = el("div", { class: "main" }), w = writer("Add a card to the board", async (t, _, b) => !!await act({ op: "card", id, do: "add", text: t }, b)); w.node.querySelector(".ib").remove(); page(...top, main, w.node); let open = "";
  const COLS = [["Needs you", ["asking", "stuck"]], ["Doing", ["doing"]], ["To do", ["todo"]], ["Done", ["done"]]]; let last;
  const draw = m => {
    last = m; const v = m.cards || [], done = v.filter(c => c.status === "done").length, on = m.status === "working" || m.status === "asking", y = main.scrollTop; main.replaceChildren(el("div", { class: "how" }, on ? el("i", { class: "spin" }) : null, el("div", {}, el("b", {}, v.length ? `${done} of ${v.length} done` : on ? "Making a plan" : "No cards yet"), m.status === "asking" ? el("span", {}, "The agent that leads has a question") : m.note && !/^\d+ of \d+ cards done$/.test(m.note) ? el("span", {}, m.note) : null), m.status === "asking" ? btn("Answer", () => location.replace("#/t/" + id), "go") : on ? btn("Stop", e => act({ op: "stop", id }, e.target), "bad") : done < v.length ? btn("Go On", e => act({ op: "team_go", id }, e.target), "go") : m.changes ? btn("Review", () => location.replace(`#/t/${id}/changes`), "go") : null));
    if (!v.length) main.append(el("div", { class: "empty" }, el("p", {}, on ? "The agent that leads looks at the job first and splits it into cards. They appear here." : "Add a card below, or ask for a plan in the conversation.")));
    for (const [n, st] of COLS) { const k = v.filter(c => st.includes(c.status)); if (!k.length) continue; main.append(el("div", { class: "sec" }, `${n} · ${k.length}`)); k.forEach((c, i) => main.append(card(c, i ? k[i - 1] : null))); } main.scrollTop = y;
  };
  const card = (c, prev) => {
    const move = (to, more) => e => act({ op: "card", id, do: "move", card: c.id, to, ...more }, e.target), wait = (c.after || []).map(a => last.cards.find(x => x.id === a && x.status !== "done")).filter(Boolean).map(x => x.title);
    const sub = { doing: c.now, asking: "Waiting for your answer", stuck: c.note, done: c.result, todo: wait.length ? "After " + wait.join(", ") : c.text }[c.status] || "", tools = [];
    if (c.status === "todo") { if (prev) tools.push(btn("Move Up", move("todo", { before: prev.id }))); tools.push(btn("Start Now", move("doing"))); } if (c.status === "stuck") tools.push(btn("Go On", move("doing"))); if (c.status === "done") tools.push(btn("Do Again", e => { const t = prompt("What should be different? You can leave this empty."); if (t !== null) move("todo", { text: t })(e); })); else tools.push(btn("Mark as Done", move("done")));
    tools.push(btn("Delete", e => { if (confirm(`Delete “${c.title}”? What was done to your files stays.`)) act({ op: "card", id, do: "delete", card: c.id }, e.target); }, "bad"));
    return el("div", { class: "card" + (c.status === "asking" || c.status === "stuck" ? " asks" : "") }, el("div", { class: "in" }, el("button", { type: "button", class: "what", onclick: () => { if (c.task) location.hash = "#/t/" + c.task; else { open = open === c.id ? "" : c.id; draw(last); } } }, el("b", {}, c.title), sub ? el("span", {}, sub.replace(/[*#`\n]+/g, " ").slice(0, 200)) : null), ib("menu", `What to do with ${c.title}`, () => { open = open === c.id ? "" : c.id; draw(last); })), open === c.id ? el("div", { class: "row" }, tools) : null);
  };
  follow(id, j => { head(j.task); draw(j.task); });
}

function changes(id, top, head) {
  const main = el("div", { class: "main" }), bar = el("div", { class: "write", hidden: true }); page(...top, main, bar); let last = null;
  const decide = (o, path) => async e => { if (o === "discard" && !path && !confirm("Throw away all changes this agent made?")) return; const j = await act({ op: o, id, ...(path ? { path } : {}) }, e.target); if (j) { toast(o === "keep" ? "Kept in your files." : "Thrown away."); load(); } };
  async function load() {
    const j = await act({ op: "changes", id }); if (!j) return; bar.hidden = !j.changes.length; bar.replaceChildren(el("div", { class: "row" }, btn("Discard All", decide("discard"), "bad"), btn("Keep All", decide("keep"), "go"))); if (!j.changes.length) return main.replaceChildren(el("div", { class: "empty" }, el("h2", {}, "No changes"), el("p", {}, "When the agent changes your files, you decide here what to keep.")));
    main.replaceChildren(...j.changes.map(c => { const body = el("div", { hidden: true }), b = el("button", { type: "button", "aria-expanded": false, onclick: async () => { body.hidden = !body.hidden; b.setAttribute("aria-expanded", !body.hidden); if (body.hidden || body.children.length) return; const d = c.dir ? { lines: [] } : await act({ op: "diff", id, path: c.path }); if (!d) return; body.append(d.text ? el("pre", { class: "diff" }, d.lines.map(l => el("div", { class: l[0] === "+" ? "p" : l[0] === "-" ? "m" : "" }, l))) : el("p", { class: "dim small warn" }, c.dir ? "A folder." : "This file has no text to compare."), el("div", { class: "row" }, btn("Discard", decide("discard", c.path), "bad"), btn("Keep", decide("keep", c.path), "go"))); } }, el("span", {}, c.path), el("em", { class: c.kind }, { added: "New", changed: "Changed", deleted: "Deleted" }[c.kind])); return el("div", { class: "file" }, b, c.warn ? el("div", { class: "warn" }, c.warn) : null, body); }));
  }
  follow(id, j => { head(j.task); const k = j.task.changes + j.task.status; if (k !== last) { last = k; load(); } });
}

function screen(id, top, head) {
  let take = false, have = "", timer, press = null; const img = el("img", { alt: "The agent's screen", draggable: false }), none = el("div", { class: "empty" }, el("h2", {}, "No screen yet"), el("p", {}, "It appears here when the agent opens apps on its own desktop.")), box = el("div", { class: "screen" }, none), send = (...actions) => act({ op: "input", id, actions });
  const f = el("input", { type: "text", placeholder: "Type on its screen", "aria-label": "Type on its screen", autocapitalize: "off", autocomplete: "off" }), type = async () => { if (f.value) { const text = f.value; f.value = ""; await send({ do: "type", text }); } else await send({ do: "key", keys: "enter" }); }; f.addEventListener("keydown", e => { if (e.key === "Enter") type(); });
  const tools = el("div", { hidden: true }, el("div", { class: "keys" }, [["Enter", "enter"], ["Esc", "esc"], ["Tab", "tab"], ["Delete", "backspace"], ["←", "left"], ["↑", "up"], ["↓", "down"], ["→", "right"], ["Ctrl C", "ctrl+c"], ["Ctrl V", "ctrl+v"]].map(([n, keys]) => el("button", { type: "button", onclick: () => send({ do: "key", keys }) }, n))), el("div", { class: "line" }, f, el("button", { type: "button", class: "send", "aria-label": "Type", onclick: type }, icon("send"))));
  const b = btn("Take Control", () => { take = !take; b.textContent = take ? "Give Back Control" : "Take Control"; tools.hidden = !take; box.classList.toggle("take", take); }), bar = el("div", { class: "write", hidden: true }, tools, el("div", { class: "row" }, b)); page(...top, box, bar);
  const at = e => { const r = img.getBoundingClientRect(); return { x: Math.round((e.clientX - r.left) * img.naturalWidth / r.width), y: Math.round((e.clientY - r.top) * img.naturalHeight / r.height) }; };
  img.addEventListener("pointerdown", e => { if (!take) return; e.preventDefault(); img.setPointerCapture(e.pointerId); const p = { ...at(e), sx: e.clientX, sy: e.clientY }; press = p; clearTimeout(timer); timer = setTimeout(() => { if (press === p) { press = null; send({ do: "right_click", x: p.x, y: p.y }); if (navigator.vibrate) navigator.vibrate(20); } }, 550); });
  img.addEventListener("pointermove", e => { if (press && Math.hypot(e.clientX - press.sx, e.clientY - press.sy) > 12) clearTimeout(timer); }); img.addEventListener("pointercancel", () => { press = null; clearTimeout(timer); }); img.addEventListener("contextmenu", e => take && e.preventDefault());
  img.addEventListener("pointerup", e => { clearTimeout(timer); const p = press; press = null; if (!p) return; const dy = e.clientY - p.sy; if (Math.hypot(e.clientX - p.sx, dy) < 12) send({ do: "click", x: p.x, y: p.y }); else send({ do: "scroll", x: p.x, y: p.y, amount: Math.max(-12, Math.min(12, Math.round(-dy / 22))) }); });
  const c = stop; (async () => { while (!c.signal.aborted) { let ms = take ? 350 : 1200; try { const j = await call({ op: "screen", id, have }, c.signal); if (c.signal.aborted) return; if (!j.same) { have = j.hash || ""; const on = !!j.image; if (on) img.src = "data:image/png;base64," + j.image; const n = on ? img : none; if (box.firstChild !== n) box.replaceChildren(n); bar.hidden = !on; } } catch (e) { if (c.signal.aborted) return; ms = 2500; } await new Promise(r => setTimeout(r, document.hidden ? 4000 : ms)); } })(); follow(id, j => head(j.task));
}

/** Jobs that are done again and again. They are made on the computer; here they can be started. */
async function again() {
  const main = el("div", { class: "main" }); page(el("div", { class: "top" }, ib("back", "All tasks", () => location.hash = "#/"), el("h1", {}, "Routines")), main); const j = await act({ op: "routines" }); if (!j) return;
  for (const r of j.routines) { const b = btn("Run", async () => { const t = await act({ op: "routine_run", id: r.id }, b); if (t) location.hash = "#/t/" + t.id; }, "go"), at = r.when.every === "none" ? "" : r.on ? r.words : r.words + ", paused"; main.append(el("div", { class: "sheet" }, el("h2", {}, r.name), el("p", {}, [at, r.last ? "last run " + when(r.last.at) : ""].filter(Boolean).join(" · ") || "Runs when you start it"), b)); }
  if (!j.routines.length) main.append(el("div", { class: "empty" }, el("img", { src: "/icon.png", alt: "" }), el("h2", {}, "No routines yet"), el("p", {}, "On your computer, open Agents and press Teach by Showing. Do a job once, and your agent can do it from then on.")));
}

async function mine() {
  const main = el("div", { class: "main" }); page(el("div", { class: "top" }, ib("back", "Back", () => location.hash = "#/"), el("h1", {}, "This phone")), main); const j = await act({ op: "hello" }); if (!j) return; about = j; const k = "#k=" + encodeURIComponent(btoa(JSON.stringify(me)));
  const box = (t, p, ...n) => el("div", { class: "sheet" }, el("h2", {}, t), el("p", {}, p), ...n), link = (u, t) => el("a", { class: "btn go", href: u + "/" + k, rel: "noreferrer" }, t);
  main.append(box(j.host || "Your computer", `Connected as “${j.me}”. New tasks go to ${j.model || "the model set on the computer"}.`));
  const apple = /iPhone|iPad/.test(navigator.userAgent) && !navigator.standalone, can = isSecureContext && "serviceWorker" in navigator && "PushManager" in window && "Notification" in window;
  if (can) { const b = btn(j.push ? "Turn Off" : "Turn On", async () => { b.disabled = true; if (await bell(!j.push)) mine(); b.disabled = false; }, j.push ? "" : "go"); main.append(box("Notifications", j.push ? "This phone tells you when an agent needs you or is done, also when this page is closed. A tap opens this computer, even at a new address." : "Hear when an agent needs you or is done, also when this page is closed.", b)); }
  else if (apple && isSecureContext) main.append(box("Notifications", "On an iPhone, notifications work from the Home Screen: tap Share, then Add to Home Screen. Copy the connection here, open Meridian from the Home Screen, and paste it there as the code. This works best with an address of your own, because the free one changes.", btn("Copy the Connection", async () => { try { await navigator.clipboard.writeText("k=" + btoa(JSON.stringify(me))); toast("Copied. Anyone who has it can control your agents, so paste it only there."); } catch { toast("It could not be copied."); } })));
  else main.append(box("Notifications", "They work when you open this website with the Everywhere address, which has a certificate."));
  if (j.url && location.origin !== j.url) main.append(box("Away from home", "This address works from everywhere while your computer is on. It changes when the computer restarts, so come back here at home for the new one.", link(j.url, "Open the Everywhere Address"))); else if (!j.url) main.append(box("Away from home", "This website can only be opened from the same network. To use it everywhere, choose Everywhere on the computer, in Settings under Phone."));
  if (j.lan.length && location.protocol === "https:") main.append(box("At home", "In the same network as your computer you can use its own address. It stays the same more often.", link(j.lan[0], "Open the Home Address")));
  main.append(box("Disconnect", "This phone can then no longer see or control your agents.", btn("Disconnect This Phone", async e => { if (!confirm("Disconnect this phone?")) return; e.target.disabled = true; try { await call({ op: "bye" }); } catch {} keep(null); location.hash = "#/"; start(); }, "bad")));
}

function route() { if (!me) return start(); const [, a, id, tab] = location.hash.slice(1).split("/"); here = location.hash; if (a === "t" && id) task(id, tab || ""); else if (a === "me") mine(); else if (a === "files") files(id); else if (a === "again") again(); else list(); }
async function begin() {
  try { me = JSON.parse(localStorage.getItem("meridian") || "null"); } catch {} const h = location.hash, m = h.match(/^#([pk])=([^/]+)(\/.*)?$/); if (m) history.replaceState(null, "", "/" + (m[3] ? "#" + m[3] : ""));
  if (m && m[1] === "k") { try { const j = JSON.parse(atob(decodeURIComponent(m[2]))); if (/^[0-9a-f]{16}$/.test(j.id) && un64(j.key).length === 32) keep({ id: j.id, key: j.key, host: String(j.host || "") }); } catch {} }
  if (m && m[1] === "p") { page(el("div", { class: "pair" }, el("img", { src: "/icon.png", alt: "" }), el("h2", {}, "Connecting…"))); try { await pair(m[2]); } catch (e) { if (!me) return start(e instanceof TypeError ? "Your computer cannot be reached." : e.message); toast(e.message); } }
  if (me) { try { about = await call({ op: "hello" }); if (/^#[0-9a-f]{6}$/i.test(about.accent)) document.documentElement.style.setProperty("--accent", about.accent); } catch (e) { if (e instanceof Gone) return lost(); } } route();
}
addEventListener("hashchange", () => { if (/^#[pk]=/.test(location.hash)) begin(); else if (location.hash !== here) route(); }); if ("serviceWorker" in navigator) navigator.serviceWorker.addEventListener("message", e => { if (e.data && /^\//.test(e.data.to)) location.hash = "#" + e.data.to; }); begin();
})();
