"use strict";

// Only fixed examples enter the HTML templates. Clipboard, host and shell state stay in memory.
const $ = id => document.getElementById(id);
const icon = name => `<svg aria-hidden="true"><use href="#i-${name}"/></svg>`;
const hosts = ["MacBook · Local", "Vitrine · Custom", "GPU server · SSH"];
const projects = [
  ["Cellix", 0, "Developing", "code", "~/dev/cellix"],
  ["Compass", 0, "Review ready", "compass", "~/dev/compass"],
  ["Website", 0, "Idle", "folder", "~/dev/website"],
  ["Retrieval", 1, "2 agents running", "flask", "~/projects/retrieval"],
  ["Ranking", 1, "Needs input", "layers", "~/projects/ranking"],
  ["Semantic IDs", 2, "Training", "cpu", "~/experiments/semantic-ids"],
  ["T-RoPE", 2, "Idle", "layers", "~/experiments/t-rope"],
].map(([name, host, activity, symbol, path]) => ({ name, host, activity, symbol, path }));
const spaces = [
  ["Research", [0,1,2,3,4,5,6]],
  ["Development", [0,1,3]],
  ["Personal", [2]],
];
const network = {
  connected: ["Connected", ""],
  lost: ["Waiting for network", "Last known view. Input disabled until reattachment."],
  reconnecting: ["Reattaching", "Verifying the host and workspace. No input will be replayed."],
  auth: ["Authentication required", "Authenticate in the SSH session to continue. Automatic retries paused."],
  missing: ["Workspace missing", "The broker could not find this session. No agents were restarted."],
  restored: ["Restored", "Workspace verified and refreshed. Input enabled."],
};
let current = 3, space = 0, split = false, shell = false;
let sample = "cargo fmt --all --check";
const terminals = new Set(), drafts = new Map();
const system = matchMedia("(prefers-color-scheme: light)");
const light = () => $("theme").value === "auto" ? system.matches : $("theme").value === "light";
const state = i => projects[i].host === 2 ? $("network").value : "connected";
const live = i => ["connected", "restored"].includes(state(i));
const activity = i => (live(i) ? "" : "Last known · ") + projects[i].activity;

function row(i, description, selected = false) {
  const p = projects[i];
  return `<button data-open="${i}" class="row ${selected ? "selected" : ""}">
    ${icon(p.symbol)}<span>${p.name}<small>${description}</small></span>${icon("chevron")}</button>`;
}

function openWorkspace(i, terminalOnly = false) {
  if (!spaces[space][1].includes(i)) space = 0;
  current = i;
  shell = terminalOnly;
  split = false;
  $("workspace").classList.remove("focus");
  $("modal").close();
  $("launcher").hidden = true;
  $("workspace").hidden = $("home").hidden = false;
  render();
}

function pane(i) {
  const p = projects[i], [label, note] = network[state(i)];
  const disabled = live(i) ? "" : "disabled";
  const editor = `<div class="editor ${disabled ? "stale" : ""}">
    <img class="capture" alt="Cellix tour capture of queue.rs" src="${light() ? "02-code-zoom-light" : "02-code"}.png">
  </div>`;
  const terminal = `<pre>${hosts[p.host]}\n${p.path} $ ${drafts.get(i) || "▏"}</pre>`;
  return `<div class="pane">
    <div class="crumb"><strong>${hosts[p.host]} › ${p.name}</strong>
      <span class="${disabled ? "warn" : "live"}">${label}</span>
    </div>
    ${note ? `<div class="banner"><p>${note}</p><button data-config="SSH">Connection details</button></div>` : ""}
    ${shell ? "" : editor}
    ${shell || terminals.has(i) ? terminal : ""}
    <div class="actions">
      <button data-copy="${i}">Copy path to Mac</button>
      <button data-paste="${i}" ${disabled}>Paste from Mac to ${hosts[p.host].split(" · ")[0]}</button>
      ${drafts.has(i) ? "<small>Draft only · press Return in a live terminal to run</small>" : ""}
    </div>
  </div>`;
}

function render() {
  document.documentElement.classList.toggle("light", light());
  if ($("workspace").hidden) return;
  const [name, ids] = spaces[space];
  $("title").textContent = name + " · Cellix";
  $("active").textContent = shell ? "Normal terminal" : projects[current].name;
  $("projects").innerHTML = hosts.map((host, h) => {
    const group = ids.filter(i => projects[i].host === h);
    return group.length ? `<div><h2>${host}</h2>${group.map(i => row(i, activity(i), i === current)).join("")}</div>` : "";
  }).join("");
  const other = ids.find(i => projects[i].host === (projects[current].host === 0 ? 2 : 0))
    ?? ids.find(i => i !== current);
  $("panes").innerHTML = pane(current) + (split ? pane(other) : "");
  $("split").setAttribute("aria-pressed", split);
  $("split").disabled = ids.length < 2;
  $("terminal").setAttribute("aria-pressed", shell || terminals.has(current));
  $("focus").textContent = $("workspace").classList.contains("focus") ? "Exit focus" : "Focus";
  $("count").textContent = ids.length + (ids.length === 1 ? " workspace" : " workspaces");
  document.querySelectorAll("[data-space]").forEach(b => b.setAttribute("aria-pressed", +b.dataset.space === space));
}

function show(html) {
  $("detail").innerHTML = html;
  $("modal").showModal();
}

function connections(type) {
  const ssh = type === "SSH";
  const [label, message] = network[$("network").value];
  show(`<h1>Connections</h1>
    <div class="grid"><button data-config="SSH" aria-pressed="${ssh}">SSH</button>
    <button data-config="Custom" aria-pressed="${!ssh}">Custom</button></div>
    <h2>${ssh ? "GPU server" : "Vitrine"}</h2>
    <label>${ssh ? "OpenSSH alias" : "Custom command"}<input readonly value="${ssh ? "gpu-server" : "vitrine connect …"}"></label>
    <strong>${ssh ? label : "Connected"}</strong>
    <p>${ssh ? message || "Keepalive every 15 seconds · 3 missed probes" : "Manual attachment · automatic retries off"}</p>
    <p>Example profile only. No credentials are requested or saved.</p>
    ${row(ssh ? 5 : 3, "View workspace")}`);
}

function search(compass = false) {
  show(`<h1>${compass ? "Global Compass" : "Quick switcher"}</h1>
    ${compass ? "<p>Example project briefs · refreshed at 10:27</p>" :
      '<input type="search" aria-label="Search projects" placeholder="Search projects and hosts…" id="query">'}
    <div class="results" id="results"></div>`);
  const update = () => {
    const q = $("query")?.value.toLowerCase() || "";
    $("results").innerHTML = projects.map((p, i) => {
      const description = `${hosts[p.host]} · ${p.path} · ${network[state(i)][0]} · ${activity(i)}`;
      return (p.name + " " + description).toLowerCase().includes(q) ? row(i, description) : "";
    }).join("") || "<p>No matching workspaces.</p>";
  };
  if ($("query")) {
    $("query").oninput = update;
    $("query").focus();
  }
  update();
}

$("bookmarks").innerHTML = [0,3,5].map(i => row(i, hosts[projects[i].host] + " · " + projects[i].path)).join("");
$("home").onclick = () => {
  $("workspace").hidden = $("home").hidden = true;
  $("launcher").hidden = false;
  $("title").textContent = "Cellix";
};
$("network").onchange = () => {
  if (!live(5)) {
    drafts.delete(5);
    drafts.delete(6);
  }
  if ($("workspace").hidden || !document.querySelector('[data-paste="5"], [data-paste="6"]')) openWorkspace(5);
  else render();
};
$("theme").onchange = render;
system.addEventListener("change", render);
$("restore").onclick = () => openWorkspace(current);
$("shell").onclick = () => openWorkspace(0, true);
$("search").onclick = () => search();
$("compass").onclick = () => search(true);
$("sidebar").onclick = () => {
  $("workspace").classList.remove("focus");
  $("workspace").classList.toggle("collapsed");
  render();
};
$("focus").onclick = () => { $("workspace").classList.toggle("focus"); render(); };
$("terminal").onclick = () => {
  if (shell) shell = false;
  else if (!terminals.delete(current)) terminals.add(current);
  render();
};
$("split").onclick = () => { split = !split; render(); };

document.addEventListener("click", event => {
  const b = event.target.closest("button");
  if (!b || b.disabled) return;
  const d = b.dataset;
  if (d.open !== undefined) openWorkspace(+d.open);
  if (d.config) connections(d.config);
  if (d.space !== undefined) {
    space = +d.space;
    openWorkspace(spaces[space][1][0]);
  }
  if (d.copy !== undefined) {
    sample = projects[+d.copy].path;
    $("status").textContent = "Sample Mac clipboard · " + sample;
  }
  if (d.paste !== undefined && live(+d.paste)) {
    const i = +d.paste;
    drafts.set(i, sample);
    if (!shell) terminals.add(i);
    $("status").textContent = "Pasted sample text into " + projects[i].name + ". No command was sent.";
    render();
  }
});
document.addEventListener("keydown", event => {
  if ($("modal").open || !(event.metaKey || event.ctrlKey)) return;
  const key = event.key.toLowerCase();
  if (key === "k") { event.preventDefault(); search(); }
  else if (/^[123]$/.test(key)) {
    event.preventDefault();
    document.querySelector(`[data-space="${+key - 1}"]`).click();
  }
});
render();

// Deep links support repeatable review screenshots. Reload to restore the initial scenario.
const scene = location.hash.slice(1);
if (scene === "light") $("theme").value = "light";
if (scene === "recovery") $("network").value = "lost";
if (["workspace", "split", "focus", "light", "search", "compass", "recovery"].includes(scene)) {
  openWorkspace(scene === "recovery" ? 5 : scene === "split" ? 0 : 3);
}
if (["focus", "split", "search", "compass"].includes(scene)) $(scene).click();
if (scene === "connections") connections("SSH");
