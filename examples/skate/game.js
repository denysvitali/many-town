// Live many.town + Three.js street skating game.
// Streams the real 3D world via many.town's Explorer (WebGPU/WebGL2) and renders
// the skater, board, dynamic street-following rings, contact shadow and particles
// in Three.js locked 1:1 to the exact same WGS84 camera pose and projection.
import * as THREE from "three";
import { LIGHTS } from "../../sdk/three/materials.js";
import { SkateAudio } from "./audio.js";
import { cameraEuler, createPose, deltaGeo, distanceM, headingTo, stepGeo, wrapAngleDeg } from "./geo.js";

const PICTURES = ["leaves", "bark", "ground", "facades", "lawn", "hills", "relief", "shops"];
const DEFAULT_MAPS = "https://many-town.denys-358.workers.dev/rolling.fsdmap";

const SPOTS = [
  { id: "zurich-limmat", name: "Zürich · Limmatquai", lat: 47.3702, lon: 8.5432, height: 412, heading: 345 },
  { id: "zurich-opernhaus", name: "Zürich · Opernhaus", lat: 47.3658, lon: 8.5447, height: 412, heading: 325 },
  { id: "zurich-hb", name: "Zürich · Bahnhofstrasse", lat: 47.3765, lon: 8.5403, height: 414, heading: 195 },
  { id: "lugano-lake", name: "Lugano · Lakefront", lat: 45.9995, lon: 8.9517, height: 277, heading: 35 },
  { id: "lugano-lido", name: "Lugano · Lido", lat: 46.0021, lon: 8.9636, height: 277, heading: 255 },
  { id: "bissone", name: "Bissone · Lakeside", lat: 45.9506, lon: 8.9660, height: 278, heading: 350 },
];

const $ = (id) => document.getElementById(id);
const ui = {
  mapCanvas: $("map-canvas"),
  gameCanvas: $("game-canvas"),
  score: $("score"),
  best: $("best"),
  timer: $("timer"),
  rings: $("rings"),
  spot: $("spot-select"),
  speed: $("speed"),
  surface: $("surface"),
  charge: $("charge"),
  trickName: $("trick-name"),
  trickPts: $("trick-pts"),
  balanceWrap: $("balance-wrap"),
  balanceLabel: $("balance-label"),
  balanceDot: $("balance-dot"),
  overlay: $("overlay"),
  status: $("status"),
  loadBar: $("load-bar"),
  loadFill: $("load-fill"),
  runStats: $("run-stats"),
  finalScore: $("final-score"),
  finalCombo: $("final-combo"),
  finalRings: $("final-rings"),
  actions: $("card-actions"),
  credits: $("credits"),
  btnCredits: $("btn-credits"),
  btnPlay: $("btn-play"),
  btnFree: $("btn-free"),
  btnTime: $("btn-time"),
  btnMode: $("btn-mode"),
  btnMute: $("btn-mute"),
  btnReset: $("btn-reset"),
};

const DEG2RAD = Math.PI / 180;
const RAD2DEG = 180 / Math.PI;
const audio = new SkateAudio();

// ---------------------------------------------------------------------------
// Three.js overlay renderer (transparent over the live many.town canvas)
// ---------------------------------------------------------------------------
const renderer = new THREE.WebGLRenderer({
  canvas: ui.gameCanvas,
  alpha: true,
  antialias: true,
  powerPreference: "high-performance",
});
renderer.setClearColor(0x000000, 0);
renderer.toneMapping = THREE.ACESFilmicToneMapping;
renderer.toneMappingExposure = 1.0;

const scene = new THREE.Scene();
const camera = new THREE.PerspectiveCamera(60, innerWidth / innerHeight, 0.1, 2000);
camera.rotation.order = "YXZ";

const sunLight = new THREE.DirectionalLight(0xffffff, 2.2);
const hemiLight = new THREE.HemisphereLight(0x9ec5ff, 0x776858, 0.9);
const fillLight = new THREE.DirectionalLight(0x8fb4ff, 0.4);
fillLight.position.set(12, 8, -14);
scene.add(sunLight, hemiLight, fillLight);

const TIME_MODES = ["day", "sunset", "night"];
const TIME_LABELS = { day: ["☀️", " Day"], sunset: ["🌅", " Sunset"], night: ["🌙", " Night"] };
let timeIdx = 0;
let explorer = null;

function syncLighting(presetName) {
  const p = LIGHTS[presetName] || LIGHTS.day;
  const maxSun = Math.max(p.sun[0], p.sun[1], p.sun[2], 0.01);
  sunLight.color.setRGB(p.sun[0] / maxSun, p.sun[1] / maxSun, p.sun[2] / maxSun);
  sunLight.intensity = maxSun * 1.45;
  sunLight.position.set(p.toward[0] * 40, p.toward[1] * 40, p.toward[2] * 40);
  const maxSky = Math.max(p.sky[0], p.sky[1], p.sky[2], 0.01);
  hemiLight.color.setRGB(p.sky[0] / maxSky, p.sky[1] / maxSky, p.sky[2] / maxSky);
  hemiLight.groundColor.setRGB(p.ground[0] / maxSky, p.ground[1] / maxSky, p.ground[2] / maxSky);
  hemiLight.intensity = maxSky * 2.2;
  renderer.toneMappingExposure = p.exposure;
  const [icon, txt] = TIME_LABELS[presetName];
  ui.btnTime.innerHTML = `${icon}<span class="txt">${txt}</span>`;
  if (explorer) explorer.setLight(presetName);
}
syncLighting("day");

// ---------------------------------------------------------------------------
// Skater, skateboard, ground contact shadow, rings & sparks
// ---------------------------------------------------------------------------
function makeShadowTexture() {
  const c = document.createElement("canvas");
  c.width = c.height = 128;
  const g = c.getContext("2d");
  const grad = g.createRadialGradient(64, 64, 6, 64, 64, 60);
  grad.addColorStop(0, "rgba(0,0,0,0.62)");
  grad.addColorStop(0.55, "rgba(0,0,0,0.28)");
  grad.addColorStop(1, "rgba(0,0,0,0)");
  g.fillStyle = grad;
  g.fillRect(0, 0, 128, 128);
  return new THREE.CanvasTexture(c);
}

const shadowMesh = new THREE.Mesh(
  new THREE.PlaneGeometry(1.5, 2.0),
  new THREE.MeshBasicMaterial({ map: makeShadowTexture(), transparent: true, depthWrite: false }),
);
shadowMesh.rotation.x = -Math.PI / 2;
scene.add(shadowMesh);

function buildSkater() {
  const root = new THREE.Group();
  const boardPivot = new THREE.Group();
  root.add(boardPivot);

  const deckMat = new THREE.MeshStandardMaterial({ color: 0x1e2530, roughness: 0.72, metalness: 0.08 });
  const stripeMat = new THREE.MeshStandardMaterial({ color: 0xffbe3b, roughness: 0.45, metalness: 0.1 });
  const deck = new THREE.Mesh(new THREE.BoxGeometry(0.24, 0.025, 0.84), deckMat);
  deck.position.y = 0.085;
  boardPivot.add(deck);

  const stripe = new THREE.Mesh(new THREE.BoxGeometry(0.246, 0.012, 0.22), stripeMat);
  stripe.position.set(0, 0.082, 0);
  boardPivot.add(stripe);

  const nose = new THREE.Mesh(new THREE.BoxGeometry(0.235, 0.024, 0.14), deckMat);
  nose.position.set(0, 0.105, -0.45);
  nose.rotation.x = 0.26;
  boardPivot.add(nose);

  const tail = new THREE.Mesh(new THREE.BoxGeometry(0.235, 0.024, 0.14), deckMat);
  tail.position.set(0, 0.105, 0.45);
  tail.rotation.x = -0.26;
  boardPivot.add(tail);

  const truckMat = new THREE.MeshStandardMaterial({ color: 0xc8d0da, metalness: 0.82, roughness: 0.26 });
  const wheelMat = new THREE.MeshStandardMaterial({ color: 0xff5c39, roughness: 0.42 });
  const wheelGeo = new THREE.CylinderGeometry(0.032, 0.032, 0.028, 12);
  wheelGeo.rotateZ(Math.PI / 2);
  const wheels = [];
  for (const tz of [-0.26, 0.26]) {
    const axle = new THREE.Mesh(new THREE.CylinderGeometry(0.01, 0.01, 0.22, 8), truckMat);
    axle.rotation.z = Math.PI / 2;
    axle.position.set(0, 0.042, tz);
    boardPivot.add(axle);
    for (const tx of [-0.105, 0.105]) {
      const w = new THREE.Mesh(wheelGeo, wheelMat);
      w.position.set(tx, 0.034, tz);
      boardPivot.add(w);
      wheels.push(w);
    }
  }

  const body = new THREE.Group();
  body.position.y = 0.10;
  root.add(body);

  const shoeMat = new THREE.MeshStandardMaterial({ color: 0xf4f6fa, roughness: 0.65 });
  const pantsMat = new THREE.MeshStandardMaterial({ color: 0x202b3d, roughness: 0.85 });
  const jacketMat = new THREE.MeshStandardMaterial({ color: 0xd93829, roughness: 0.65 });
  const packMat = new THREE.MeshStandardMaterial({ color: 0x1a202c, roughness: 0.8 });
  const skinMat = new THREE.MeshStandardMaterial({ color: 0xe3b18a, roughness: 0.72 });
  const helmetMat = new THREE.MeshStandardMaterial({ color: 0xf2f4f8, roughness: 0.3, metalness: 0.08 });

  const leftLeg = new THREE.Mesh(new THREE.CapsuleGeometry(0.068, 0.46, 5, 8), pantsMat);
  leftLeg.position.set(-0.04, 0.38, -0.15);
  const rightLeg = new THREE.Mesh(new THREE.CapsuleGeometry(0.068, 0.46, 5, 8), pantsMat);
  rightLeg.position.set(0.04, 0.38, 0.15);
  body.add(leftLeg, rightLeg);

  const leftShoe = new THREE.Mesh(new THREE.BoxGeometry(0.11, 0.07, 0.21), shoeMat);
  leftShoe.position.set(-0.04, 0.04, -0.16);
  const rightShoe = new THREE.Mesh(new THREE.BoxGeometry(0.11, 0.07, 0.21), shoeMat);
  rightShoe.position.set(0.04, 0.04, 0.16);
  body.add(leftShoe, rightShoe);

  const torso = new THREE.Group();
  torso.position.set(0, 0.76, 0);
  body.add(torso);

  const chest = new THREE.Mesh(new THREE.CapsuleGeometry(0.15, 0.34, 6, 10), jacketMat);
  chest.position.y = 0.22;
  torso.add(chest);

  const pack = new THREE.Mesh(new THREE.BoxGeometry(0.22, 0.30, 0.11), packMat);
  pack.position.set(0, 0.24, 0.15);
  torso.add(pack);

  const head = new THREE.Mesh(new THREE.SphereGeometry(0.125, 14, 10), skinMat);
  head.position.set(0, 0.56, 0);
  torso.add(head);

  const helmet = new THREE.Mesh(
    new THREE.SphereGeometry(0.138, 14, 10, 0, Math.PI * 2, 0, Math.PI * 0.62),
    helmetMat,
  );
  helmet.position.set(0, 0.58, 0);
  torso.add(helmet);

  const armGeo = new THREE.CapsuleGeometry(0.045, 0.34, 4, 8);
  const leftArm = new THREE.Group();
  leftArm.position.set(-0.20, 0.38, 0);
  const leftArmMesh = new THREE.Mesh(armGeo, jacketMat);
  leftArmMesh.position.y = -0.19;
  leftArm.add(leftArmMesh);
  leftArm.rotation.z = -0.28;

  const rightArm = new THREE.Group();
  rightArm.position.set(0.20, 0.38, 0);
  const rightArmMesh = new THREE.Mesh(armGeo, jacketMat);
  rightArmMesh.position.y = -0.19;
  rightArm.add(rightArmMesh);
  rightArm.rotation.z = 0.28;
  torso.add(leftArm, rightArm);

  return { root, boardPivot, body, torso, leftArm, rightArm, rightLeg, wheels };
}

const skaterVis = buildSkater();
scene.add(skaterVis.root);

// Sparks & burst particles
const MAX_PARTICLES = 180;
const partGeo = new THREE.BufferGeometry();
const partPos = new Float32Array(MAX_PARTICLES * 3);
const partCol = new Float32Array(MAX_PARTICLES * 3);
partGeo.setAttribute("position", new THREE.BufferAttribute(partPos, 3));
partGeo.setAttribute("color", new THREE.BufferAttribute(partCol, 3));
const partMesh = new THREE.Points(
  partGeo,
  new THREE.PointsMaterial({ size: 0.19, vertexColors: true, transparent: true, opacity: 0.92, depthWrite: false }),
);
partMesh.frustumCulled = false;
scene.add(partMesh);

const particles = [];
function spawnBurst(lat, lon, height, count, colorHex, speed = 4.5) {
  const col = new THREE.Color(colorHex);
  for (let i = 0; i < count; i++) {
    if (particles.length >= MAX_PARTICLES) particles.shift();
    const ang = Math.random() * Math.PI * 2;
    const spd = (0.35 + Math.random() * 0.65) * speed;
    particles.push({
      lat,
      lon,
      height,
      ve: Math.cos(ang) * spd,
      vy: 1.5 + Math.random() * 3.2,
      vs: Math.sin(ang) * spd,
      life: 0.35 + Math.random() * 0.4,
      maxLife: 0.75,
      r: col.r,
      g: col.g,
      b: col.b,
    });
  }
}

// Dynamic street-following rings
const RING_COUNT = 6;
const ringGeo = new THREE.TorusGeometry(1.15, 0.11, 14, 32);
const ringInnerGeo = new THREE.TorusGeometry(0.86, 0.04, 10, 24);
const ringMat = new THREE.MeshStandardMaterial({
  color: 0xffbe3b,
  emissive: 0xff8c1a,
  emissiveIntensity: 0.55,
  roughness: 0.25,
  metalness: 0.7,
});
const ringHighMat = new THREE.MeshStandardMaterial({
  color: 0x4ce0b3,
  emissive: 0x16a37f,
  emissiveIntensity: 0.6,
  roughness: 0.25,
  metalness: 0.7,
});

const rings = [];
function createRingMesh(high) {
  const g = new THREE.Group();
  g.add(new THREE.Mesh(ringGeo, high ? ringHighMat : ringMat));
  g.add(new THREE.Mesh(ringInnerGeo, high ? ringHighMat : ringMat));
  g.visible = false;
  scene.add(g);
  return g;
}

function clearRings() {
  for (const r of rings) scene.remove(r.mesh);
  rings.length = 0;
}

function ensureRingsAhead() {
  if (!explorer) return;
  // Prune rings far behind the player (> 32 m behind).
  const fwdE = Math.sin(player.heading * DEG2RAD);
  const fwdS = -Math.cos(player.heading * DEG2RAD);
  for (let i = rings.length - 1; i >= 0; i--) {
    const r = rings[i];
    const [de, ds] = deltaGeo(player.lat, player.lon, r.lat, r.lon, player.height);
    const along = de * fwdE + ds * fwdS;
    const dist = Math.hypot(de, ds);
    if (along < -22 || dist > 260) {
      scene.remove(r.mesh);
      rings.splice(i, 1);
    }
  }
  // Extend chain ahead along the real road network from Explorer's live semantic tiles.
  while (rings.length < RING_COUNT) {
    const anchor = rings.length > 0
      ? rings[rings.length - 1]
      : { lat: player.lat, lon: player.lon, heading: player.heading, height: player.groundH };
    const stepDist = rings.length === 0 ? 22 : 24 + (rings.length % 2) * 5;
    let next = explorer.roadAhead(anchor.lat, anchor.lon, anchor.heading, stepDist, 0);
    if (!next) {
      // Fallback: continue straight along current heading if road tile is still streaming in.
      const rad = anchor.heading * DEG2RAD;
      const p = stepGeo(anchor.lat, anchor.lon, Math.sin(rad) * stepDist, -Math.cos(rad) * stepDist, anchor.height);
      const g = explorer.groundAt(p.lat, p.lon, anchor.height + 15);
      if (!g) break;
      next = { lat: p.lat, lon: p.lon, heading: anchor.heading, height: g.height };
    }
    const high = (ringsCollected + rings.length) % 3 === 2;
    rings.push({
      lat: next.lat,
      lon: next.lon,
      height: next.height + (high ? 2.25 : 1.35),
      heading: next.heading,
      high,
      mesh: createRingMesh(high),
      phase: Math.random() * Math.PI * 2,
    });
  }
}

// ---------------------------------------------------------------------------
// Game & physics state (pure WGS84 + local ENU velocity)
// ---------------------------------------------------------------------------
let activeSpot = SPOTS[0];
let mode = "timed"; // "timed" | "free"
let phase = "loading"; // "loading" | "ready" | "playing" | "finished"
let timeLeft = 90;
let score = 0;
let bestScore = Number(localStorage.getItem("many-town-skate-best") || "0");
let bestCombo = 0;
let ringsCollected = 0;
let creditsPopulated = false;
let regionsPopulated = false;
let slowFrames = 0;

ui.best.textContent = `Best: ${bestScore.toLocaleString()}`;

const player = {
  lat: activeSpot.lat,
  lon: activeSpot.lon,
  height: activeSpot.height,
  groundH: activeSpot.height,
  ve: 0,
  vy: 0,
  vs: 0,
  heading: activeSpot.heading,
  grounded: true,
  paved: true,
  slopeE: 0,
  slopeS: 0,
  grinding: false,
  grindNormal: [0, 0],
  grindBalance: 0,
  manual: false,
  manualBalance: 0,
  ollieCharge: 0,
  pushTimer: 0,
  bailTimer: 0,
  airTime: 0,
  airSpinAccum: 0,
  airSpinCredited: 0,
  trickAnim: null,
  trickTime: 0,
  comboTricks: [],
  comboBase: 0,
  comboMult: 0,
  comboGrace: 0,
  feedTimer: 0,
  feedState: "",
};

const cam = {
  lat: activeSpot.lat,
  lon: activeSpot.lon,
  height: activeSpot.height + 3,
  heading: activeSpot.heading,
  pitch: -12,
};

// ---------------------------------------------------------------------------
// Input (keyboard + touch)
// ---------------------------------------------------------------------------
const keys = new Set();
const touchState = { left: false, right: false, push: false, ollie: false, flip: false, grind: false };

function setTrickFeed(name, ptsText, stateClass = "") {
  ui.trickName.textContent = name;
  ui.trickName.className = `trick-name ${stateClass}`;
  ui.trickPts.textContent = ptsText;
  player.feedTimer = 1.8;
  player.feedState = stateClass;
}

function addComboTrick(name, pts) {
  player.comboTricks.push(name);
  player.comboBase += pts;
  player.comboMult += 1;
  player.comboGrace = 0.85;
  const label = player.comboTricks.slice(-4).join(" + ");
  setTrickFeed(label, `${player.comboBase.toLocaleString()} × ${player.comboMult}`);
}

function bankCombo() {
  if (player.comboMult === 0) return;
  const total = player.comboBase * player.comboMult;
  score += total;
  if (total > bestCombo) bestCombo = total;
  if (score > bestScore) {
    bestScore = score;
    localStorage.setItem("many-town-skate-best", String(bestScore));
    ui.best.textContent = `Best: ${bestScore.toLocaleString()}`;
  }
  ui.score.textContent = score.toLocaleString();
  setTrickFeed(`${player.comboTricks.slice(-3).join(" + ")}!`, `+${total.toLocaleString()}`, "banked");
  player.comboTricks = [];
  player.comboBase = 0;
  player.comboMult = 0;
  player.comboGrace = 0;
}

function bailCombo(reason = "BAILED!") {
  if (player.comboMult > 0) {
    setTrickFeed(reason, `Lost ${(player.comboBase * player.comboMult).toLocaleString()}`, "bailed");
  } else {
    setTrickFeed(reason, "", "bailed");
  }
  player.comboTricks = [];
  player.comboBase = 0;
  player.comboMult = 0;
  player.comboGrace = 0;
  player.grinding = false;
  player.manual = false;
  player.trickAnim = null;
  player.bailTimer = 0.85;
  player.ve *= 0.25;
  player.vs *= 0.25;
  audio.playBail();
  spawnBurst(player.lat, player.lon, player.height + 0.3, 18, 0xff5c39, 4.2);
}

function triggerOllie() {
  const power = Math.max(0.28, player.ollieCharge);
  player.ollieCharge = 0;
  const wasGrinding = player.grinding;
  const wasManual = player.manual;
  player.grinding = false;
  player.manual = false;
  player.grounded = false;
  player.vy = 5.4 + power * 3.8;
  player.airTime = 0;
  player.airSpinAccum = 0;
  player.airSpinCredited = 0;
  audio.playOllie(power);
  if (wasGrinding) {
    // Pop slightly away from the wall on dismount.
    player.ve += player.grindNormal[0] * 2.4;
    player.vs += player.grindNormal[1] * 2.4;
    addComboTrick("Wall Pop", 150);
  } else if (wasManual) {
    addComboTrick("Manual Pop", 120);
  } else if (power > 0.72) {
    addComboTrick("Big Ollie", 100);
  }
}

function triggerAirTrick(kind) {
  if (player.grounded || player.grinding || player.trickAnim) return;
  player.trickAnim = kind;
  player.trickTime = 0;
  audio.playTrick();
  const table = {
    kickflip: ["Kickflip", 250],
    shuvit: ["360 Shuvit", 300],
    backflip: ["Backflip", 500],
  };
  const [name, pts] = table[kind];
  addComboTrick(name, pts);
  spawnBurst(player.lat, player.lon, player.height + 0.25, 10, 0x4ce0b3, 3.0);
}

addEventListener("keydown", (e) => {
  if (["Space", "ArrowUp", "ArrowDown", "ArrowLeft", "ArrowRight"].includes(e.code)) e.preventDefault();
  audio.unlock();
  if (e.repeat) return;
  keys.add(e.code);
  if (e.code === "KeyT") {
    timeIdx = (timeIdx + 1) % TIME_MODES.length;
    syncLighting(TIME_MODES[timeIdx]);
  }
  if (e.code === "KeyM") toggleMute();
  if (e.code === "KeyR" && phase === "playing") resetSkaterToSpot(activeSpot, false);
  if (phase !== "playing" || player.bailTimer > 0) return;
  if (e.code === "KeyJ") triggerAirTrick("kickflip");
  if (e.code === "KeyK") triggerAirTrick("shuvit");
  if (e.code === "KeyL") triggerAirTrick("backflip");
});

addEventListener("keyup", (e) => {
  keys.delete(e.code);
  if (e.code === "Space" && phase === "playing" && (player.grounded || player.grinding) && player.bailTimer <= 0) {
    triggerOllie();
  }
});

addEventListener("blur", () => {
  keys.clear();
  for (const k of Object.keys(touchState)) touchState[k] = false;
});

function bindTouchBtn(id, key, onPress, onRelease) {
  const el = $(id);
  if (!el) return;
  const down = (e) => {
    e.preventDefault();
    audio.unlock();
    touchState[key] = true;
    el.classList.add("active");
    if (onPress) onPress();
  };
  const up = (e) => {
    e.preventDefault();
    if (!touchState[key]) return;
    touchState[key] = false;
    el.classList.remove("active");
    if (onRelease) onRelease();
  };
  el.addEventListener("pointerdown", down);
  el.addEventListener("pointerup", up);
  el.addEventListener("pointercancel", up);
  el.addEventListener("pointerleave", up);
}

bindTouchBtn("t-left", "left");
bindTouchBtn("t-right", "right");
bindTouchBtn("t-push", "push");
bindTouchBtn("t-grind", "grind");
bindTouchBtn("t-flip", "flip", () => {
  if (phase !== "playing" || player.bailTimer > 0) return;
  if (!player.grounded && !player.grinding) {
    const tricks = ["kickflip", "shuvit", "backflip"];
    triggerAirTrick(tricks[Math.floor(Math.random() * tricks.length)]);
  }
});
bindTouchBtn("t-ollie", "ollie", null, () => {
  if (phase === "playing" && (player.grounded || player.grinding) && player.bailTimer <= 0) triggerOllie();
});

// ---------------------------------------------------------------------------
// Spot management & reset
// ---------------------------------------------------------------------------
function populateSpotMenu() {
  ui.spot.innerHTML = "";
  for (const s of SPOTS) {
    const opt = document.createElement("option");
    opt.value = s.id;
    opt.textContent = s.name;
    ui.spot.appendChild(opt);
  }
  ui.spot.value = activeSpot.id;
}
populateSpotMenu();

function resetSkaterToSpot(spot, snapToRoad = true) {
  activeSpot = spot;
  let lat = spot.lat;
  let lon = spot.lon;
  let heading = spot.heading;
  let height = spot.height;

  if (explorer) {
    const landed = snapToRoad ? explorer.landAt(spot.lat, spot.lon, spot.heading) : null;
    if (landed) {
      lat = landed.lat;
      lon = landed.lon;
      heading = landed.heading;
      height = landed.height;
    } else {
      const g = explorer.groundAt(spot.lat, spot.lon, 2500);
      if (g) height = g.height;
    }
  }

  player.lat = lat;
  player.lon = lon;
  player.height = height;
  player.groundH = height;
  player.heading = heading;
  const rad = heading * DEG2RAD;
  player.ve = Math.sin(rad) * 4.5;
  player.vs = -Math.cos(rad) * 4.5;
  player.vy = 0;
  player.grounded = true;
  player.paved = true;
  player.grinding = false;
  player.manual = false;
  player.ollieCharge = 0;
  player.bailTimer = 0;
  player.trickAnim = null;
  player.comboTricks = [];
  player.comboBase = 0;
  player.comboMult = 0;
  player.comboGrace = 0;

  // Snap chase camera cleanly behind the skater.
  const back = stepGeo(lat, lon, -Math.sin(rad) * 5.2, Math.cos(rad) * 5.2, height);
  cam.lat = back.lat;
  cam.lon = back.lon;
  cam.height = height + 2.4;
  cam.heading = heading;
  cam.pitch = -11;
  if (explorer) explorer.setPose(cam.lat, cam.lon, cam.height, cam.heading, cam.pitch);

  clearRings();
  ensureRingsAhead();
}

function startRun(selectedMode) {
  audio.unlock();
  mode = selectedMode;
  score = 0;
  bestCombo = 0;
  ringsCollected = 0;
  timeLeft = 90;
  phase = "playing";
  ui.score.textContent = "0";
  ui.rings.textContent = "Rings 0";
  ui.btnMode.innerHTML = mode === "timed" ? '⏱<span class="txt"> Timed</span>' : '∞<span class="txt"> Free</span>';
  ui.overlay.classList.add("hidden");
  resetSkaterToSpot(activeSpot, true);
  setTrickFeed(activeSpot.name, "Drop in & carve the streets!");
}

function finishRun() {
  bankCombo();
  phase = "finished";
  ui.status.textContent = "Time's up! Switch towns or drop back in to beat your high score.";
  ui.loadBar.style.display = "none";
  ui.runStats.style.display = "grid";
  ui.finalScore.textContent = score.toLocaleString();
  ui.finalCombo.textContent = bestCombo.toLocaleString();
  ui.finalRings.textContent = String(ringsCollected);
  ui.btnPlay.textContent = "Run Again (90s)";
  ui.actions.style.display = "flex";
  ui.overlay.classList.remove("hidden");
}

function toggleMute() {
  audio.setMuted(!audio.muted);
  ui.btnMute.textContent = audio.muted ? "🔇" : "🔊";
}

ui.btnPlay.onclick = () => startRun("timed");
ui.btnFree.onclick = () => startRun("free");
ui.btnTime.onclick = () => {
  timeIdx = (timeIdx + 1) % TIME_MODES.length;
  syncLighting(TIME_MODES[timeIdx]);
};
ui.btnMode.onclick = () => {
  if (phase === "playing") startRun(mode === "timed" ? "free" : "timed");
};
ui.btnMute.onclick = toggleMute;
ui.btnReset.onclick = () => {
  if (phase === "playing") resetSkaterToSpot(activeSpot, true);
};
ui.btnCredits.onclick = () => ui.credits.classList.toggle("open");
ui.spot.onchange = () => {
  const found = SPOTS.find((s) => s.id === ui.spot.value);
  if (!found) return;
  activeSpot = found;
  // Jump camera over to stream the new town immediately.
  if (explorer) {
    const rad = found.heading * DEG2RAD;
    const back = stepGeo(found.lat, found.lon, -Math.sin(rad) * 5.2, Math.cos(rad) * 5.2, found.height);
    explorer.setPose(back.lat, back.lon, found.height + 3, found.heading, -12);
  }
  resetSkaterToSpot(found, true);
  setTrickFeed(found.name, "Streaming live tiles…");
};

// ---------------------------------------------------------------------------
// Physics step using live Explorer ground + building queries
// ---------------------------------------------------------------------------
function sampleGroundWithSlope(lat, lon, under) {
  const g = explorer.groundAt(lat, lon, under);
  if (!g) return null;
  const pe = stepGeo(lat, lon, 1.0, 0, g.height);
  const ps = stepGeo(lat, lon, 0, 1.0, g.height);
  const ge = explorer.groundAt(pe.lat, pe.lon, g.height + 1.5);
  const gs = explorer.groundAt(ps.lat, ps.lon, g.height + 1.5);
  const slopeE = ge ? Math.max(-0.45, Math.min(0.45, ge.height - g.height)) : 0;
  const slopeS = gs ? Math.max(-0.45, Math.min(0.45, gs.height - g.height)) : 0;
  return { height: g.height, paved: g.paved, slopeE, slopeS };
}

function stepPhysics(dt) {
  if (!explorer) return;

  // Keep player snapped to real ground when idle on the title screen.
  if (phase !== "playing") {
    const g = sampleGroundWithSlope(player.lat, player.lon, player.height + 2.5);
    if (g) {
      player.groundH = g.height;
      player.height = g.height;
      player.slopeE = g.slopeE;
      player.slopeS = g.slopeS;
    }
    return;
  }

  if (mode === "timed") {
    timeLeft = Math.max(0, timeLeft - dt);
    const m = Math.floor(timeLeft / 60);
    const s = Math.floor(timeLeft % 60);
    ui.timer.textContent = `${String(m).padStart(2, "0")}:${String(s).padStart(2, "0")}`;
    ui.timer.classList.toggle("low", timeLeft < 15);
    if (timeLeft <= 0) {
      finishRun();
      return;
    }
  } else {
    ui.timer.textContent = "FREE";
    ui.timer.classList.remove("low");
  }

  const left = keys.has("KeyA") || keys.has("ArrowLeft") || touchState.left;
  const right = keys.has("KeyD") || keys.has("ArrowRight") || touchState.right;
  const steer = (right ? 1 : 0) - (left ? 1 : 0);
  const push = keys.has("KeyW") || keys.has("ArrowUp") || touchState.push;
  const manualKey = keys.has("KeyS") || keys.has("ArrowDown");
  const grindKey = keys.has("KeyE") || keys.has("ShiftLeft") || keys.has("ShiftRight") || touchState.grind;
  const ollieHold = keys.has("Space") || touchState.ollie;

  if (player.bailTimer > 0) {
    player.bailTimer = Math.max(0, player.bailTimer - dt);
  }

  if (player.feedTimer > 0) {
    player.feedTimer -= dt;
    if (player.feedTimer <= 0 && player.comboMult === 0) {
      ui.trickName.textContent = "";
      ui.trickPts.textContent = "";
    }
  }

  const gNow = sampleGroundWithSlope(player.lat, player.lon, player.height + 2.0);
  if (gNow) {
    player.groundH = gNow.height;
    player.paved = gNow.paved;
    player.slopeE = gNow.slopeE;
    player.slopeS = gNow.slopeS;
  }

  // Trick animation progress
  if (player.trickAnim) {
    const dur = player.trickAnim === "backflip" ? 0.56 : 0.42;
    player.trickTime += dt;
    if (player.trickTime >= dur) {
      player.trickAnim = null;
      player.trickTime = 0;
    }
  }

  const hSpeed = Math.hypot(player.ve, player.vs);
  const rad = player.heading * DEG2RAD;
  const fwdE = Math.sin(rad);
  const fwdS = -Math.cos(rad);

  if (player.grinding) {
    // Wall-ride / ledge grind along a real building wall!
    player.grindBalance += (steer * 1.9 + (Math.random() - 0.5) * 1.45) * dt;
    if (Math.abs(player.grindBalance) > 1.0) {
      bailCombo("LOST BALANCE!");
    } else {
      const grindSpd = Math.max(7.5, hSpeed);
      player.ve = fwdE * grindSpd;
      player.vs = fwdS * grindSpd;
      player.vy = 0;
      const step = stepGeo(player.lat, player.lon, player.ve * dt, player.vs * dt, player.height);
      player.lat = step.lat;
      player.lon = step.lon;
      const gGrind = explorer.groundAt(player.lat, player.lon, player.height + 1.5);
      if (gGrind) player.height = gGrind.height + 0.55;
      player.comboBase += Math.round(115 * dt);
      if (Math.random() < 0.6) spawnBurst(player.lat, player.lon, player.height, 2, 0xffbe3b, 2.4);

      const wall = explorer.wallPush(player.lat, player.lon, 0.9, 1.35);
      if (!wall || !grindKey) {
        player.grinding = false;
        player.grounded = false;
        player.vy = 1.8;
      } else {
        const pushStep = stepGeo(player.lat, player.lon, wall[0] * 0.45, wall[1] * 0.45, player.height);
        player.lat = pushStep.lat;
        player.lon = pushStep.lon;
      }
    }
  } else if (player.grounded) {
    // Carve steering
    const turnRate = (115 - Math.min(48, hSpeed * 2.2)) * (player.manual ? 0.65 : 1.0);
    player.heading = (player.heading + steer * turnRate * dt + 360) % 360;
    const nRad = player.heading * DEG2RAD;
    const nfE = Math.sin(nRad);
    const nfS = -Math.cos(nRad);

    // Align horizontal momentum to board carve direction
    let speed = Math.hypot(player.ve, player.vs);
    const align = Math.min(1, dt * 8.5);
    if (speed > 0.2) {
      const curE = player.ve / speed;
      const curS = player.vs / speed;
      const mixE = curE + (nfE - curE) * align;
      const mixS = curS + (nfS - curS) * align;
      const mLen = Math.hypot(mixE, mixS) || 1;
      player.ve = (mixE / mLen) * speed;
      player.vs = (mixS / mLen) * speed;
    }

    // Real downhill gravity from the live terrain slope!
    player.ve += -player.slopeE * 11.5 * dt;
    player.vs += -player.slopeS * 11.5 * dt;

    // Push forward
    if (push && player.bailTimer <= 0) {
      player.pushTimer += dt * 7.5;
      const maxPush = player.paved ? 16.5 : 11.5;
      const along = player.ve * nfE + player.vs * nfS;
      if (along < maxPush) {
        const accel = (player.paved ? 10.5 : 7.0) * dt;
        player.ve += nfE * accel;
        player.vs += nfS * accel;
      }
    } else {
      player.pushTimer = 0;
    }

    // Surface drag (paved streets glide fast; grass/offroad slows you down)
    const drag = player.paved ? 0.34 : 1.35;
    const damp = Math.max(0, 1 - drag * dt);
    player.ve *= damp;
    player.vs *= damp;

    // Manual balance
    if (manualKey && speed > 3.5 && player.bailTimer <= 0) {
      if (!player.manual) {
        player.manual = true;
        player.manualBalance = 0;
        addComboTrick("Manual", 140);
      }
      player.manualBalance += (steer * 1.4 + (Math.random() - 0.5) * 1.3) * dt;
      player.comboBase += Math.round(70 * dt);
      if (Math.abs(player.manualBalance) > 1.0) bailCombo("MANUAL BAIL!");
    } else if (player.manual) {
      player.manual = false;
      player.comboGrace = 0.5;
    }

    // Ollie charge
    if (ollieHold && player.bailTimer <= 0) {
      player.ollieCharge = Math.min(1, player.ollieCharge + dt * 1.9);
    }

    // Advance on ellipsoid
    const nextPos = stepGeo(player.lat, player.lon, player.ve * dt, player.vs * dt, player.height);
    player.lat = nextPos.lat;
    player.lon = nextPos.lon;

    // Real building wall collision & wall-grind entry!
    const wall = explorer.wallPush(player.lat, player.lon, 0.8, 0.85);
    if (wall) {
      const [pe, ps] = wall;
      const wLen = Math.hypot(pe, ps) || 1;
      const ne = pe / wLen;
      const ns = ps / wLen;
      const pushed = stepGeo(player.lat, player.lon, pe, ps, player.height);
      player.lat = pushed.lat;
      player.lon = pushed.lon;

      const vn = player.ve * ne + player.vs * ns;
      if (grindKey && hSpeed > 5.5 && Math.abs(vn) < hSpeed * 0.72 && player.bailTimer <= 0) {
        // Snap into a wall-ride grind along the facade!
        const t1e = -ns;
        const t1s = ne;
        const dot = player.ve * t1e + player.vs * t1s;
        const te = dot >= 0 ? t1e : -t1e;
        const ts = dot >= 0 ? t1s : -t1s;
        player.grinding = true;
        player.manual = false;
        player.grindNormal = [ne, ns];
        player.grindBalance = 0;
        player.heading = ((Math.atan2(te, -ts) * RAD2DEG) + 360) % 360;
        addComboTrick("Wall Grind", 320);
      } else if (vn < 0) {
        // Smooth elastic slide / bounce off the real building wall
        player.ve -= 1.35 * vn * ne;
        player.vs -= 1.35 * vn * ns;
        if (-vn > 11.0 && player.bailTimer <= 0) {
          bailCombo("SLAMMED WALL!");
        }
      }
    }

    // Stick to real ground height (or launch off a steep drop/ledge!)
    const gAfter = explorer.groundAt(player.lat, player.lon, player.height + 1.4);
    if (gAfter) {
      if (player.height - gAfter.height > 0.75) {
        player.grounded = false;
        player.vy = 0;
        player.airTime = 0;
      } else {
        player.height = gAfter.height;
        player.groundH = gAfter.height;
        player.vy = 0;
      }
    }

    // Bank combo after grace timer
    if (player.comboMult > 0 && !player.manual && !player.grinding) {
      player.comboGrace -= dt;
      if (player.comboGrace <= 0) bankCombo();
    }
  } else {
    // Airborne!
    player.airTime += dt;
    player.vy -= 17.5 * dt;
    const spinStep = steer * 270 * dt;
    player.heading = (player.heading + spinStep + 360) % 360;
    player.airSpinAccum += Math.abs(spinStep);
    if (player.airSpinAccum - player.airSpinCredited >= 180) {
      player.airSpinCredited += 180;
      addComboTrick(player.airSpinCredited >= 360 ? "360 Spin" : "180 Spin", 180);
    }

    const nextPos = stepGeo(player.lat, player.lon, player.ve * dt, player.vs * dt, player.height);
    player.lat = nextPos.lat;
    player.lon = nextPos.lon;
    player.height += player.vy * dt;

    // Building collision while airborne (can catch a wall grind mid-air!)
    const above = Math.max(0.4, player.height - player.groundH);
    const wall = explorer.wallPush(player.lat, player.lon, above, 0.85);
    if (wall) {
      const [pe, ps] = wall;
      const wLen = Math.hypot(pe, ps) || 1;
      const ne = pe / wLen;
      const ns = ps / wLen;
      const pushed = stepGeo(player.lat, player.lon, pe, ps, player.height);
      player.lat = pushed.lat;
      player.lon = pushed.lon;
      if (grindKey && hSpeed > 4.5 && player.bailTimer <= 0) {
        const t1e = -ns;
        const t1s = ne;
        const dot = player.ve * t1e + player.vs * t1s;
        const te = dot >= 0 ? t1e : -t1e;
        const ts = dot >= 0 ? t1s : -t1s;
        player.grinding = true;
        player.grounded = false;
        player.trickAnim = null;
        player.grindNormal = [ne, ns];
        player.grindBalance = 0;
        player.heading = ((Math.atan2(te, -ts) * RAD2DEG) + 360) % 360;
        addComboTrick("Air Wallride", 380);
      } else {
        const vn = player.ve * ne + player.vs * ns;
        if (vn < 0) {
          player.ve -= 1.3 * vn * ne;
          player.vs -= 1.3 * vn * ns;
        }
      }
    }

    // Touchdown
    const gLand = explorer.groundAt(player.lat, player.lon, player.height + 1.5);
    if (gLand && player.height <= gLand.height) {
      player.height = gLand.height;
      player.groundH = gLand.height;
      player.vy = 0;
      player.grounded = true;
      if (player.trickAnim) {
        bailCombo("LANDED MID-TRICK!");
      } else {
        audio.playLand(player.airTime > 0.6);
        if (player.airTime > 0.72) addComboTrick("Big Air", 200);
        if (manualKey && hSpeed > 3.5) {
          player.manual = true;
          player.manualBalance = 0;
          addComboTrick("Manual Link", 160);
        } else {
          player.comboGrace = 0.65;
        }
      }
      player.airTime = 0;
      player.airSpinAccum = 0;
      player.airSpinCredited = 0;
    }
  }

  // Ring collection & dynamic street streaming
  ensureRingsAhead();
  for (let i = rings.length - 1; i >= 0; i--) {
    const r = rings[i];
    const dHoriz = distanceM(player.lat, player.lon, r.lat, r.lon);
    const dVert = Math.abs(player.height + 0.9 - r.height);
    if (dHoriz < 2.15 && dVert < 2.1) {
      ringsCollected += 1;
      ui.rings.textContent = `Rings ${ringsCollected}`;
      audio.playRing(player.comboMult + 1);
      addComboTrick(r.high ? "High Ring" : "Street Ring", r.high ? 350 : 250);
      spawnBurst(r.lat, r.lon, r.height, 26, r.high ? 0x4ce0b3 : 0xffbe3b, 5.2);
      scene.remove(r.mesh);
      rings.splice(i, 1);
      ensureRingsAhead();
    }
  }

  // Update particles
  for (let i = particles.length - 1; i >= 0; i--) {
    const p = particles[i];
    p.life -= dt;
    if (p.life <= 0) {
      particles.splice(i, 1);
      continue;
    }
    p.vy -= 9.8 * dt;
    const step = stepGeo(p.lat, p.lon, p.ve * dt, p.vs * dt, p.height);
    p.lat = step.lat;
    p.lon = step.lon;
    p.height += p.vy * dt;
  }

  // HUD updates
  const kmh = Math.round(Math.hypot(player.ve, player.vs) * 3.6);
  ui.speed.textContent = String(kmh);
  ui.surface.textContent = player.grinding
    ? "wall grind"
    : !player.grounded
      ? "airborne"
      : player.manual
        ? "manual"
        : player.paved
          ? "paved street"
          : "off-road";
  ui.charge.style.width = `${Math.round(player.ollieCharge * 100)}%`;

  const showBal = player.grinding || player.manual;
  ui.balanceWrap.classList.toggle("show", showBal);
  if (showBal) {
    ui.balanceLabel.textContent = player.grinding ? "WALL GRIND BALANCE" : "MANUAL BALANCE";
    const val = player.grinding ? player.grindBalance : player.manualBalance;
    ui.balanceDot.style.left = `${50 + val * 44}%`;
  }

  audio.updateRoll(
    Math.hypot(player.ve, player.vs),
    player.grounded,
    player.grinding,
    player.paved ? "asphalt" : "grass",
  );
}

// ---------------------------------------------------------------------------
// Collision-safe chase camera + 1:1 sync between Explorer and Three.js
// ---------------------------------------------------------------------------
function updateCameraAndScene(dt, nowSec) {
  const hSpeed = Math.hypot(player.ve, player.vs);
  const steer = (keys.has("KeyD") || keys.has("ArrowRight") || touchState.right ? 1 : 0)
    - (keys.has("KeyA") || keys.has("ArrowLeft") || touchState.left ? 1 : 0);

  // Smooth chase heading toward skater's travel direction (or idle orbit on title card)
  let targetHeading = player.heading;
  if (phase !== "playing") {
    targetHeading = (player.heading + Math.sin(nowSec * 0.35) * 14 + 360) % 360;
  } else if (hSpeed > 2.5 && player.grounded) {
    targetHeading = ((Math.atan2(player.ve, -player.vs) * RAD2DEG) + 360) % 360;
  }
  const diffH = wrapAngleDeg(targetHeading - cam.heading);
  cam.heading = (cam.heading + diffH * Math.min(1, dt * 6.5) + 360) % 360;

  const camRad = cam.heading * DEG2RAD;
  const distBack = 4.9 + Math.min(1.6, hSpeed * 0.08);
  const targetHeight = player.height + 2.35 + Math.min(0.45, hSpeed * 0.02);

  // Pull camera in along the arm if a building wall stands behind the skater.
  let safeDist = distBack;
  if (explorer) {
    for (let frac = 0.35; frac <= 1.0; frac += 0.2) {
      const test = stepGeo(
        player.lat,
        player.lon,
        -Math.sin(camRad) * distBack * frac,
        Math.cos(camRad) * distBack * frac,
        targetHeight,
      );
      if (explorer.wallPush(test.lat, test.lon, 2.0, 0.7)) {
        safeDist = Math.max(1.8, distBack * Math.max(0.25, frac - 0.18));
        break;
      }
    }
  }

  const desired = stepGeo(
    player.lat,
    player.lon,
    -Math.sin(camRad) * safeDist,
    Math.cos(camRad) * safeDist,
    targetHeight,
  );
  const [de, ds] = deltaGeo(cam.lat, cam.lon, desired.lat, desired.lon, cam.height);
  const follow = Math.min(1, dt * 11);
  const moved = stepGeo(cam.lat, cam.lon, de * follow, ds * follow, cam.height);
  cam.lat = moved.lat;
  cam.lon = moved.lon;

  // Never dip camera below terrain behind the skater.
  let minCamH = player.groundH + 1.1;
  if (explorer) {
    const gCam = explorer.groundAt(cam.lat, cam.lon, targetHeight + 4);
    if (gCam) minCamH = Math.max(minCamH, gCam.height + 0.9);
  }
  const clampedTargetH = Math.max(minCamH, targetHeight);
  cam.height += (clampedTargetH - cam.height) * Math.min(1, dt * 10);

  // Compute exact pitch aiming at skater's upper body (player.height + 1.15 m).
  const lookHoriz = Math.max(0.5, distanceM(cam.lat, cam.lon, player.lat, player.lon));
  const lookVert = (player.height + 1.18) - cam.height;
  const targetPitch = Math.atan2(lookVert, lookHoriz) * RAD2DEG;
  cam.pitch += (targetPitch - cam.pitch) * Math.min(1, dt * 10);

  // 1) Push exact pose into many.town Explorer!
  if (explorer) {
    explorer.setPose(cam.lat, cam.lon, cam.height, cam.heading, cam.pitch);
  }

  // 2) Match Three.js camera 1:1 to Explorer's exact pose & FOV!
  const pose = createPose(cam.lat, cam.lon, cam.height);
  const eul = cameraEuler(cam.heading, cam.pitch);
  camera.position.set(0, 0, 0);
  camera.rotation.set(eul.x, eul.y, eul.z, eul.order);

  // Place skater in camera-relative local ENU metres.
  const [sx, sy, sz] = pose.relative(player.lat, player.lon, player.height);
  skaterVis.root.position.set(sx, sy, sz);
  skaterVis.root.rotation.order = "YXZ";
  skaterVis.root.rotation.y = -player.heading * DEG2RAD;
  skaterVis.root.rotation.z = player.grounded ? -steer * Math.min(0.24, hSpeed * 0.018) : 0;
  skaterVis.root.rotation.x = player.manual ? 0.22 : 0;

  // Board trick rotations & wheel spin
  const wheelSpin = hSpeed * dt / 0.032;
  for (const w of skaterVis.wheels) w.rotation.x -= wheelSpin;

  skaterVis.boardPivot.rotation.set(0, 0, 0);
  skaterVis.body.rotation.set(0, 0, 0);
  skaterVis.body.position.y = 0.10 - player.ollieCharge * 0.16;
  if (player.trickAnim === "kickflip") {
    skaterVis.boardPivot.rotation.z = (player.trickTime / 0.42) * Math.PI * 2;
  } else if (player.trickAnim === "shuvit") {
    skaterVis.boardPivot.rotation.y = (player.trickTime / 0.42) * Math.PI * 2;
  } else if (player.trickAnim === "backflip") {
    skaterVis.body.rotation.x = (player.trickTime / 0.56) * Math.PI * 2;
    skaterVis.boardPivot.rotation.x = skaterVis.body.rotation.x;
  }
  skaterVis.leftArm.rotation.z = -0.32 - (player.grounded ? 0 : 0.45) - (player.grinding ? 0.55 : 0);
  skaterVis.rightArm.rotation.z = 0.32 + (player.grounded ? 0 : 0.45) + (player.grinding ? 0.55 : 0);
  skaterVis.rightLeg.rotation.x = player.pushTimer > 0 ? Math.sin(player.pushTimer) * 0.55 : 0;

  // Contact shadow on real street surface underneath skater
  const above = Math.max(0, player.height - player.groundH);
  const [shx, shy, shz] = pose.relative(player.lat, player.lon, player.groundH + 0.04);
  shadowMesh.position.set(shx, shy, shz);
  const sc = Math.max(0.42, 1.0 - above * 0.14);
  shadowMesh.scale.set(sc, sc, 1);
  shadowMesh.material.opacity = Math.max(0.18, 0.9 - above * 0.22);

  // Place rings & cull any occluded behind real buildings!
  for (const r of rings) {
    const [rx, ry, rz] = pose.relative(r.lat, r.lon, r.height + Math.sin(nowSec * 3.1 + r.phase) * 0.14);
    r.mesh.position.set(rx, ry, rz);
    r.mesh.rotation.y = -r.heading * DEG2RAD + Math.sin(nowSec * 1.4 + r.phase) * 0.25;
    r.mesh.visible = !explorer || explorer.visible(cam.lat, cam.lon, cam.height, r.lat, r.lon, r.height);
  }

  // Update particle buffer in camera-relative coords
  for (let i = 0; i < MAX_PARTICLES; i++) {
    if (i < particles.length) {
      const p = particles[i];
      const [px, py, pz] = pose.relative(p.lat, p.lon, p.height);
      partPos[i * 3] = px;
      partPos[i * 3 + 1] = py;
      partPos[i * 3 + 2] = pz;
      const fade = Math.max(0, p.life / p.maxLife);
      partCol[i * 3] = p.r * fade;
      partCol[i * 3 + 1] = p.g * fade;
      partCol[i * 3 + 2] = p.b * fade;
    } else {
      partPos[i * 3] = 0;
      partPos[i * 3 + 1] = -9999;
      partPos[i * 3 + 2] = 0;
    }
  }
  partGeo.attributes.position.needsUpdate = true;
  partGeo.attributes.color.needsUpdate = true;
}

// ---------------------------------------------------------------------------
// Resize & live metadata sync
// ---------------------------------------------------------------------------
function syncSize() {
  const w = Math.max(1, innerWidth);
  const h = Math.max(1, innerHeight);
  const coarse = matchMedia("(pointer:coarse),(max-width:820px)").matches;
  const dpr = Math.min(devicePixelRatio || 1, coarse ? 1.5 : 2);
  const pw = Math.round(w * dpr);
  const ph = Math.round(h * dpr);

  if (ui.mapCanvas.width !== pw || ui.mapCanvas.height !== ph) {
    ui.mapCanvas.width = pw;
    ui.mapCanvas.height = ph;
  }
  if (explorer) {
    explorer.resize(pw, ph);
    camera.fov = explorer.fov();
  }
  renderer.setPixelRatio(dpr);
  renderer.setSize(w, h, false);
  camera.aspect = w / h;
  camera.updateProjectionMatrix();
}
addEventListener("resize", syncSize);

function syncLiveCreditsAndRegions() {
  if (!explorer) return;
  if (!creditsPopulated) {
    const list = explorer.credits();
    if (list && list.length > 0) {
      creditsPopulated = true;
      ui.credits.textContent = "Live map: ";
      list.forEach((c, idx) => {
        if (idx > 0) ui.credits.append(" · ");
        if (c.url && c.url.startsWith("https://")) {
          const a = document.createElement("a");
          a.href = c.url;
          a.target = "_blank";
          a.rel = "noopener";
          a.textContent = c.text;
          ui.credits.append(a);
        } else {
          ui.credits.append(c.text);
        }
      });
    }
  }
  if (!regionsPopulated) {
    const regs = explorer.regions();
    if (regs && regs.length > 0) {
      regionsPopulated = true;
      for (const r of regs) {
        if (!r.link || SPOTS.some((s) => s.name.toLowerCase().includes(r.name.toLowerCase()))) continue;
        const m = r.link.replace(/^#/, "").split(",").map(Number);
        if (m.length >= 2 && Number.isFinite(m[0]) && Number.isFinite(m[1])) {
          const spot = {
            id: `region-${r.id}`,
            name: r.name,
            lat: m[0],
            lon: m[1],
            height: Number.isFinite(m[2]) ? m[2] : 400,
            heading: Number.isFinite(m[3]) ? m[3] : 0,
          };
          SPOTS.push(spot);
          const opt = document.createElement("option");
          opt.value = spot.id;
          opt.textContent = spot.name;
          ui.spot.appendChild(opt);
        }
      }
    }
  }
}

// ---------------------------------------------------------------------------
// Bootstrap live many.town Explorer + animation loop
// ---------------------------------------------------------------------------
async function boot() {
  const params = new URLSearchParams(location.search);
  const mapsUrl = params.get("maps")
    || (document.body.dataset.maps && !document.body.dataset.maps.includes("{{")
      ? document.body.dataset.maps
      : DEFAULT_MAPS);
  const assets = document.body.dataset.assets && !document.body.dataset.assets.includes("{{")
    ? document.body.dataset.assets
    : "../";
  const assetsUrl = new URL(assets, location.href).href;

  try {
    ui.status.innerHTML = "Loading the <strong>many.town</strong> 3D engine &amp; landscape textures…";
    ui.loadFill.style.width = "18%";

    const [mod, ...pics] = await Promise.all([
      import(assetsUrl + "page.js"),
      ...PICTURES.map((name) =>
        fetch(`${assetsUrl}${name}.webp`).then((r) => {
          if (!r.ok) throw new Error(`${r.url}: ${r.status}`);
          return r.arrayBuffer();
        }).then((buf) => new Uint8Array(buf)),
      ),
    ]);

    ui.loadFill.style.width = "48%";
    await mod.default({ module_or_path: assetsUrl + "page_bg.wasm" });
    ui.loadFill.style.width = "64%";

    syncSize();
    const worker = new Worker(assetsUrl + "decoder.js", { type: "module" });
    worker.addEventListener("error", (ev) => {
      console.error("decoder worker error", ev.message || ev);
    });
    const startLink = `#${activeSpot.lat},${activeSpot.lon},${activeSpot.height + 3},${activeSpot.heading},-12`;
    explorer = await mod.Explorer.open(ui.mapCanvas, mapsUrl, startLink, false, worker, pics);
    explorer.setFree(true);
    explorer.setLight(TIME_MODES[timeIdx]);
    syncSize();

    ui.status.innerHTML = "Streaming live Zürich tiles from <strong>many.town</strong>…";
    ui.loadFill.style.width = "74%";
    resetSkaterToSpot(activeSpot, false);

    let last = performance.now();
    function tick(now) {
      requestAnimationFrame(tick);
      const dt = Math.min(0.05, Math.max(0.001, (now - last) / 1000));
      last = now;

      if (explorer.lost()) {
        ui.status.textContent = "Graphics context was lost. Reload to continue.";
        ui.overlay.classList.remove("hidden");
        return;
      }

      syncLiveCreditsAndRegions();

      if (phase === "loading") {
        const st = explorer.status();
        const g = explorer.groundAt(activeSpot.lat, activeSpot.lon, 2500);
        if (st.needed > 0) {
          const pct = 74 + Math.round((st.loaded / Math.max(1, st.needed)) * 24);
          ui.loadFill.style.width = `${Math.min(98, pct)}%`;
          ui.status.innerHTML = `Streaming live tiles from <strong>many.town</strong> (${st.loaded}/${st.needed})…`;
        } else {
          const kb = Math.round((st.downloaded || 0) / 1024);
          const extra = st.failed ? ` · retries: ${st.failed}` : "";
          ui.status.innerHTML = `Indexing live map (${st.state}, ${kb} KB${extra})…`;
        }
        if (st.shown && g) {
          phase = "ready";
          resetSkaterToSpot(activeSpot, true);
          ui.loadBar.style.display = "none";
          ui.status.innerHTML =
            "Skate live across the real <strong>many.town</strong> 3D world — stream Zürich, Lugano, and beyond in real time, chain flip tricks, wall grinds &amp; street rings.";
          ui.actions.style.display = "flex";
        }
      }

      if (phase !== "loading") {
        stepPhysics(dt);
        updateCameraAndScene(dt, now / 1000);
      }

      // Draw live map first, then Three.js skater/rings synced in the same frame!
      explorer.frame(now);
      if (phase !== "loading") {
        renderer.render(scene, camera);
      }

      // Adaptive quality safeguard on slow GPUs
      if (phase === "playing" && dt > 0.045) {
        slowFrames += 1;
        if (slowFrames === 45 && explorer.status().high) {
          explorer.lowerQuality();
        }
      } else {
        slowFrames = Math.max(0, slowFrames - 1);
      }
    }
    requestAnimationFrame(tick);
  } catch (err) {
    console.error(err);
    ui.loadBar.style.display = "none";
    ui.status.innerHTML = `Could not start the live many.town map in this browser: <code>${String(err.message || err)}</code>`;
  }
}

boot();
