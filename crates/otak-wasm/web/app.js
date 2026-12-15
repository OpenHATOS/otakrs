// Deployable WebTAK-compatible browser map frontend powered by @openhatos/otak-wasm.
// Build the wasm package with `just wasm` (wasm-pack build --target web) into ../pkg/.

import initWasm, { OtakWasmClient } from "../pkg/otak_wasm.js";

const BASEMAPS = {
  osm: "https://tile.openstreetmap.org/{z}/{x}/{y}.png",
  topo: "https://tile.opentopomap.org/{z}/{x}/{y}.png",
  dark: "https://a.basemaps.cartocdn.com/dark_all/{z}/{x}/{y}.png",
};

const state = {
  client: null,
  ws: null,
  centerLat: 38.8977,
  centerLon: -77.0365,
  zoom: 12,
  basemap: "osm",
  showGrid: false,
  measuring: false,
  measurePts: [],
  tiles: new Map(),
  chatLog: [],
  alerts: [],
  callsign: "WEBTAK-OP",
  uid: `webtak-${Math.random().toString(16).slice(2, 10)}`,
};

const canvas = document.getElementById("mapCanvas");
const ctx = canvas.getContext("2d");

function project(lat, lon, zoom) {
  const scale = 256 * Math.pow(2, zoom);
  const x = ((lon + 180) / 360) * scale;
  const sinLat = Math.sin((lat * Math.PI) / 180);
  const y = (0.5 - Math.log((1 + sinLat) / (1 - sinLat)) / (4 * Math.PI)) * scale;
  return { x, y };
}

function unproject(px, py, zoom) {
  const scale = 256 * Math.pow(2, zoom);
  const lon = (px / scale) * 360 - 180;
  const n = Math.PI - (2 * Math.PI * py) / scale;
  const lat = (180 / Math.PI) * Math.atan(0.5 * (Math.exp(n) - Math.exp(-n)));
  return { lat, lon };
}

function haversineMeters(a, b) {
  const R = 6371008.8;
  const dLat = ((b.lat - a.lat) * Math.PI) / 180;
  const dLon = ((b.lon - a.lon) * Math.PI) / 180;
  const lat1 = (a.lat * Math.PI) / 180;
  const lat2 = (b.lat * Math.PI) / 180;
  const h =
    Math.sin(dLat / 2) ** 2 + Math.cos(lat1) * Math.cos(lat2) * Math.sin(dLon / 2) ** 2;
  return 2 * R * Math.asin(Math.sqrt(Math.min(1, h)));
}

function bearingDeg(a, b) {
  const lat1 = (a.lat * Math.PI) / 180;
  const lat2 = (b.lat * Math.PI) / 180;
  const dLon = ((b.lon - a.lon) * Math.PI) / 180;
  const y = Math.sin(dLon) * Math.cos(lat2);
  const x = Math.cos(lat1) * Math.sin(lat2) - Math.sin(lat1) * Math.cos(lat2) * Math.cos(dLon);
  return ((Math.atan2(y, x) * 180) / Math.PI + 360) % 360;
}

function getTile(z, x, y) {
  const count = 1 << z;
  const wx = ((x % count) + count) % count;
  if (y < 0 || y >= count) return null;
  const key = `${state.basemap}/${z}/${wx}/${y}`;
  if (state.tiles.has(key)) return state.tiles.get(key);
  const img = new Image();
  img.crossOrigin = "anonymous";
  img.onload = () => render();
  img.src = BASEMAPS[state.basemap]
    .replace("{z}", String(z))
    .replace("{x}", String(wx))
    .replace("{y}", String(y));
  state.tiles.set(key, img);
  return img;
}

function render() {
  const rect = canvas.getBoundingClientRect();
  if (canvas.width !== rect.width || canvas.height !== rect.height) {
    canvas.width = rect.width;
    canvas.height = rect.height;
  }
  ctx.fillStyle = "#0b1119";
  ctx.fillRect(0, 0, canvas.width, canvas.height);

  const center = project(state.centerLat, state.centerLon, state.zoom);
  const originX = center.x - canvas.width / 2;
  const originY = center.y - canvas.height / 2;

  const minTx = Math.floor(originX / 256);
  const maxTx = Math.floor((originX + canvas.width) / 256);
  const minTy = Math.floor(originY / 256);
  const maxTy = Math.floor((originY + canvas.height) / 256);

  for (let tx = minTx; tx <= maxTx; tx++) {
    for (let ty = minTy; ty <= maxTy; ty++) {
      const tile = getTile(state.zoom, tx, ty);
      if (tile && tile.complete && tile.naturalWidth > 0) {
        ctx.drawImage(tile, tx * 256 - originX, ty * 256 - originY, 256, 256);
      }
    }
  }

  if (state.showGrid) {
    ctx.strokeStyle = "rgba(255,255,255,0.25)";
    ctx.lineWidth = 1;
    for (let tx = minTx; tx <= maxTx; tx++) {
      const sx = tx * 256 - originX;
      ctx.beginPath();
      ctx.moveTo(sx, 0);
      ctx.lineTo(sx, canvas.height);
      ctx.stroke();
    }
    for (let ty = minTy; ty <= maxTy; ty++) {
      const sy = ty * 256 - originY;
      ctx.beginPath();
      ctx.moveTo(0, sy);
      ctx.lineTo(canvas.width, sy);
      ctx.stroke();
    }
  }

  if (state.client) {
    const markers = JSON.parse(state.client.markers_json());
    for (const m of Object.values(markers)) {
      const p = project(m.lat, m.lon, state.zoom);
      const sx = p.x - originX;
      const sy = p.y - originY;
      ctx.fillStyle = "#ef4444";
      ctx.beginPath();
      ctx.arc(sx, sy, 6, 0, Math.PI * 2);
      ctx.fill();
      ctx.strokeStyle = "#fff";
      ctx.stroke();
      ctx.fillStyle = "#fff";
      ctx.fillText(m.callsign || m.uid, sx + 9, sy + 4);
    }

    const units = JSON.parse(state.client.units_json());
    for (const u of Object.values(units)) {
      const p = project(u.lat, u.lon, state.zoom);
      const sx = p.x - originX;
      const sy = p.y - originY;
      const hostile = (u.cot_type || "").startsWith("a-h-");
      ctx.fillStyle = hostile ? "#ff8080" : "#80e0ff";
      ctx.strokeStyle = "#000";
      ctx.lineWidth = 1.5;
      ctx.fillRect(sx - 8, sy - 6, 16, 12);
      ctx.strokeRect(sx - 8, sy - 6, 16, 12);
      ctx.fillStyle = "#fff";
      ctx.fillText(u.callsign || u.uid, sx + 11, sy + 4);
    }
  }

  if (state.measuring && state.measurePts.length > 0) {
    ctx.strokeStyle = "#ffc107";
    ctx.lineWidth = 2.5;
    ctx.beginPath();
    state.measurePts.forEach((pt, idx) => {
      const p = project(pt.lat, pt.lon, state.zoom);
      const sx = p.x - originX;
      const sy = p.y - originY;
      if (idx === 0) ctx.moveTo(sx, sy);
      else ctx.lineTo(sx, sy);
    });
    ctx.stroke();
  }

  document.getElementById("zoomReadout").textContent = `Z${state.zoom}`;
}

function refreshSidebar() {
  if (!state.client) return;
  const filter = document.getElementById("contactFilter").value.trim().toLowerCase();
  const units = Object.values(JSON.parse(state.client.units_json()));
  const contactList = document.getElementById("contactList");
  contactList.innerHTML = "";
  for (const u of units) {
    const label = `${u.callsign || u.uid} (${u.team || "No team"})`;
    if (filter && !label.toLowerCase().includes(filter)) continue;
    const li = document.createElement("li");
    li.textContent = `${label} · ${u.lat.toFixed(4)}, ${u.lon.toFixed(4)}`;
    li.onclick = () => {
      state.centerLat = u.lat;
      state.centerLon = u.lon;
      render();
    };
    contactList.appendChild(li);
  }

  const markerList = document.getElementById("markerList");
  markerList.innerHTML = "";
  for (const m of Object.values(JSON.parse(state.client.markers_json()))) {
    const li = document.createElement("li");
    li.textContent = `${m.callsign || m.uid} · ${m.lat.toFixed(4)}, ${m.lon.toFixed(4)}`;
    markerList.appendChild(li);
  }

  const chatList = document.getElementById("chatList");
  chatList.innerHTML = "";
  for (const entry of state.chatLog.slice(-50)) {
    const li = document.createElement("li");
    li.textContent = entry;
    chatList.appendChild(li);
  }

  const alertList = document.getElementById("alertList");
  alertList.innerHTML = "";
  for (const a of state.alerts.slice(-20)) {
    const li = document.createElement("li");
    li.textContent = a;
    alertList.appendChild(li);
  }
}

async function connectToServer() {
  const baseUrl =
    document.getElementById("serverUrl").value.trim() || window.location.origin;
  const username = document.getElementById("username").value.trim();
  const password = document.getElementById("password").value;
  const badge = document.getElementById("statusBadge");

  try {
    badge.textContent = "Authenticating…";
    if (username) {
      const body = OtakWasmClient.login_form_body(username, password);
      const res = await fetch(`${baseUrl.replace(/\/$/, "")}/oauth/token`, {
        method: "POST",
        headers: { "content-type": "application/x-www-form-urlencoded" },
        credentials: "include",
        body,
      });
      if (!res.ok) throw new Error(`OAuth login failed (${res.status})`);
      state.callsign = username.toUpperCase();
    }

    // Discover server capabilities and session status when running against otak-server.
    await fetch(`${baseUrl.replace(/\/$/, "")}/otak/api/v1/capabilities`, {
      credentials: "include",
    }).catch(() => {});
    await fetch(`${baseUrl.replace(/\/$/, "")}/otak/api/v1/session`, {
      credentials: "include",
    }).catch(() => {});

    const wsUrl = OtakWasmClient.connect_url(baseUrl);
    const ws = new WebSocket(wsUrl);
    ws.binaryType = "arraybuffer";
    ws.onopen = () => {
      badge.textContent = "Connected (/takproto/1)";
      badge.classList.add("connected");
    };
    ws.onmessage = (ev) => {
      if (!(ev.data instanceof ArrayBuffer)) return;
      const decoded = JSON.parse(
        state.client.on_frame(new Uint8Array(ev.data), Date.now())
      );
      for (const item of decoded) {
        if (item.cotType === "b-t-f") {
          state.chatLog.push(`${item.uid}: ${item.xml.slice(0, 120)}`);
        } else if (item.cotType.startsWith("b-a-o-")) {
          state.alerts.push(`EMERGENCY ${item.uid} @ ${item.lat.toFixed(4)}, ${item.lon.toFixed(4)}`);
        }
      }
      refreshSidebar();
      render();
    };
    ws.onclose = () => {
      badge.textContent = "Disconnected";
      badge.classList.remove("connected");
    };
    state.ws = ws;
  } catch (err) {
    badge.textContent = err.message || "Connection failed";
  }
}

async function boot() {
  await initWasm();
  state.client = new OtakWasmClient(state.uid, state.callsign);
  document.getElementById("serverUrl").value = window.location.origin;

  document.getElementById("connectBtn").onclick = connectToServer;
  document.getElementById("basemapSelect").onchange = (e) => {
    state.basemap = e.target.value;
    render();
  };
  document.getElementById("gridBtn").onclick = (e) => {
    state.showGrid = !state.showGrid;
    e.target.classList.toggle("active", state.showGrid);
    render();
  };
  document.getElementById("measureBtn").onclick = (e) => {
    state.measuring = !state.measuring;
    state.measurePts = [];
    e.target.classList.toggle("active", state.measuring);
    document.getElementById("measureReadout").textContent = "";
    render();
  };
  document.getElementById("gotoInput").addEventListener("keydown", (e) => {
    if (e.key !== "Enter") return;
    const parts = e.target.value.replace(",", " ").trim().split(/\s+/).map(Number);
    if (parts.length === 2 && Number.isFinite(parts[0]) && Number.isFinite(parts[1])) {
      state.centerLat = parts[0];
      state.centerLon = parts[1];
      render();
    }
  });
  document.getElementById("alert911Btn").onclick = () => {
    const now = new Date().toISOString();
    const stale = new Date(Date.now() + 600_000).toISOString();
    const xml = `<event version="2.0" uid="emerg-${Date.now()}" type="b-a-o-tbl" how="h-g-i-g-o" time="${now}" start="${now}" stale="${stale}"><point lat="${state.centerLat}" lon="${state.centerLon}" hae="0" ce="10" le="10"/><detail><contact callsign="${state.callsign}"/><emergency type="911 Alert">${state.callsign}</emergency></detail></event>`;
    const frame = state.client.encode_xml_to_v1(xml);
    if (state.ws && state.ws.readyState === WebSocket.OPEN) {
      state.ws.send(frame);
    }
    state.alerts.push(`911 SENT @ ${state.centerLat.toFixed(4)}, ${state.centerLon.toFixed(4)}`);
    refreshSidebar();
  };

  document.getElementById("chatForm").onsubmit = (e) => {
    e.preventDefault();
    const room = document.getElementById("chatRoom").value.trim() || "All";
    const text = document.getElementById("chatInput").value.trim();
    if (!text) return;
    const frame = state.client.encode_geochat_to_v1(
      room,
      state.callsign,
      state.uid,
      text,
      Date.now()
    );
    if (state.ws && state.ws.readyState === WebSocket.OPEN) {
      state.ws.send(frame);
    }
    state.chatLog.push(`[${room}] me: ${text}`);
    document.getElementById("chatInput").value = "";
    refreshSidebar();
  };

  document.getElementById("contactFilter").oninput = refreshSidebar;
  document.querySelectorAll(".tabs button").forEach((btn) => {
    btn.onclick = () => {
      document.querySelectorAll(".tabs button").forEach((b) => b.classList.remove("active"));
      document.querySelectorAll(".tab-panel").forEach((p) => p.classList.remove("active"));
      btn.classList.add("active");
      document.getElementById(`tab-${btn.dataset.tab}`).classList.add("active");
    };
  });

  let dragging = false;
  let moved = false;
  let lastX = 0;
  let lastY = 0;

  canvas.addEventListener("mousedown", (e) => {
    dragging = true;
    moved = false;
    lastX = e.clientX;
    lastY = e.clientY;
  });

  window.addEventListener("mousemove", (e) => {
    const rect = canvas.getBoundingClientRect();
    const center = project(state.centerLat, state.centerLon, state.zoom);
    const originX = center.x - canvas.width / 2;
    const originY = center.y - canvas.height / 2;
    const pos = unproject(originX + (e.clientX - rect.left), originY + (e.clientY - rect.top), state.zoom);
    document.getElementById("coordReadout").textContent = `${pos.lat.toFixed(5)}, ${pos.lon.toFixed(5)}`;

    if (!dragging) return;
    const dx = e.clientX - lastX;
    const dy = e.clientY - lastY;
    if (Math.hypot(dx, dy) > 2) moved = true;
    lastX = e.clientX;
    lastY = e.clientY;
    const next = unproject(center.x - dx, center.y - dy, state.zoom);
    state.centerLat = Math.max(-85, Math.min(85, next.lat));
    state.centerLon = ((next.lon + 540) % 360) - 180;
    render();
  });

  window.addEventListener("mouseup", (e) => {
    if (!dragging) return;
    dragging = false;
    if (moved) return;
    const rect = canvas.getBoundingClientRect();
    const center = project(state.centerLat, state.centerLon, state.zoom);
    const pos = unproject(
      center.x - canvas.width / 2 + (e.clientX - rect.left),
      center.y - canvas.height / 2 + (e.clientY - rect.top),
      state.zoom
    );
    if (state.measuring) {
      state.measurePts.push(pos);
      if (state.measurePts.length >= 2) {
        const a = state.measurePts[state.measurePts.length - 2];
        const b = state.measurePts[state.measurePts.length - 1];
        const d = haversineMeters(a, b);
        const brg = bearingDeg(a, b);
        document.getElementById("measureReadout").textContent =
          `R&B: ${(d >= 1000 ? `${(d / 1000).toFixed(2)} km` : `${d.toFixed(0)} m`)} @ ${brg.toFixed(1)}°`;
      }
      render();
    } else if (state.client) {
      const uid = `pin-${Date.now()}`;
      const frame = state.client.encode_pin_to_v1(
        uid,
        `PIN-${uid.slice(-4)}`,
        "a-u-G",
        pos.lat,
        pos.lon,
        Date.now()
      );
      state.client.on_frame(frame, Date.now());
      if (state.ws && state.ws.readyState === WebSocket.OPEN) {
        state.ws.send(frame);
      }
      refreshSidebar();
      render();
    }
  });

  canvas.addEventListener("wheel", (e) => {
    e.preventDefault();
    state.zoom = Math.max(2, Math.min(19, state.zoom + (e.deltaY < 0 ? 1 : -1)));
    render();
  });

  window.addEventListener("resize", render);
  render();
}

boot();
