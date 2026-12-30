// Limmat Line — a downhill street-skating & trick combo demo on real many.town 3D streets.
// Uses sdk/three/materials.js directly for map-render calibrated materials, lighting, and credits.
import * as THREE from "three";
import { GLTFLoader } from "three/addons/loaders/GLTFLoader.js";
import {
  applyManyTownMaterials,
  createManyTownLighting,
  formatCredits,
} from "../../sdk/three/materials.js";
import { SkateAudio } from "./audio.js";
import { CityCollider } from "./collider.js";

const TIME_ORDER = ["day", "sunset", "night"];
const TIME_LABELS = { day: '☀️<span class="txt"> Day</span>', sunset: '🌅<span class="txt"> Sunset</span>', night: '🌙<span class="txt"> Night</span>' };

const params = new URLSearchParams(location.search);
const MAP_DIR = (params.get("map") ?? "./map").replace(/\/+$/, "");

// ------------------------------------------------------------ Skater rig
function buildSkater() {
  const root = new THREE.Group();
  const boardPivot = new THREE.Group();
  root.add(boardPivot);

  // Deck
  const deckGeo = new THREE.BoxGeometry(0.24, 0.032, 0.88);
  const deckMat = new THREE.MeshStandardMaterial({ color: 0x1a1e28, roughness: 0.78 });
  const deck = new THREE.Mesh(deckGeo, deckMat);
  deck.position.y = 0.09;
  deck.castShadow = true;
  boardPivot.add(deck);

  // Bright underside graphic stripe
  const stripe = new THREE.Mesh(
    new THREE.BoxGeometry(0.22, 0.01, 0.80),
    new THREE.MeshStandardMaterial({ color: 0xff5c39, roughness: 0.4 }),
  );
  stripe.position.y = 0.072;
  boardPivot.add(stripe);

  // Wheels
  const wheelGeo = new THREE.CylinderGeometry(0.034, 0.034, 0.032, 10);
  wheelGeo.rotateZ(Math.PI / 2);
  const wheelMat = new THREE.MeshStandardMaterial({ color: 0xffbe3b, roughness: 0.45 });
  const wheels = [];
  for (const [wx, wz] of [[-0.10, -0.26], [0.10, -0.26], [-0.10, 0.26], [0.10, 0.26]]) {
    const w = new THREE.Mesh(wheelGeo, wheelMat);
    w.position.set(wx, 0.036, wz);
    boardPivot.add(w);
    wheels.push(w);
  }

  // Articulated stylized skater
  const body = new THREE.Group();
  body.position.y = 0.11;
  root.add(body);

  const pantsMat = new THREE.MeshStandardMaterial({ color: 0x26354d, roughness: 0.85 });
  const hoodieMat = new THREE.MeshStandardMaterial({ color: 0xff5c39, roughness: 0.75 });
  const skinMat = new THREE.MeshStandardMaterial({ color: 0xe6b898, roughness: 0.65 });
  const helmetMat = new THREE.MeshStandardMaterial({ color: 0xf4f6fa, roughness: 0.35 });
  const shoeMat = new THREE.MeshStandardMaterial({ color: 0xffffff, roughness: 0.6 });

  const legGeo = new THREE.CapsuleGeometry(0.075, 0.42, 4, 8);
  const legL = new THREE.Mesh(legGeo, pantsMat);
  legL.position.set(0, 0.34, -0.18);
  legL.castShadow = true;
  const legR = new THREE.Mesh(legGeo, pantsMat);
  legR.position.set(0, 0.34, 0.18);
  legR.castShadow = true;
  body.add(legL, legR);

  for (const sz of [-0.19, 0.19]) {
    const shoe = new THREE.Mesh(new THREE.BoxGeometry(0.14, 0.07, 0.20), shoeMat);
    shoe.position.set(0, 0.04, sz);
    body.add(shoe);
  }

  const torso = new THREE.Mesh(new THREE.CapsuleGeometry(0.15, 0.40, 6, 10), hoodieMat);
  torso.position.set(0, 0.88, 0);
  torso.castShadow = true;
  body.add(torso);

  const armGeo = new THREE.CapsuleGeometry(0.052, 0.38, 4, 8);
  const armL = new THREE.Mesh(armGeo, hoodieMat);
  armL.position.set(-0.22, 0.78, -0.06);
  armL.rotation.z = -0.35;
  const armR = new THREE.Mesh(armGeo, hoodieMat);
  armR.position.set(0.22, 0.78, 0.06);
  armR.rotation.z = 0.35;
  body.add(armL, armR);

  const head = new THREE.Mesh(new THREE.SphereGeometry(0.135, 12, 10), skinMat);
  head.position.set(0, 1.32, 0);
  head.castShadow = true;
  body.add(head);

  const helmet = new THREE.Mesh(
    new THREE.SphereGeometry(0.152, 12, 8, 0, Math.PI * 2, 0, Math.PI * 0.58),
    helmetMat,
  );
  helmet.position.set(0, 1.34, 0);
  body.add(helmet);

  return { root, boardPivot, body, armL, armR, wheels };
}

// ------------------------------------------------------------ Spark & dust particles
class ParticlePool {
  constructor(scene, count = 120) {
    this.items = [];
    const geo = new THREE.BoxGeometry(0.07, 0.07, 0.07);
    for (let i = 0; i < count; i++) {
      const mat = new THREE.MeshBasicMaterial({ color: 0xffbe3b, transparent: true, opacity: 0 });
      const mesh = new THREE.Mesh(geo, mat);
      mesh.visible = false;
      scene.add(mesh);
      this.items.push({ mesh, vel: new THREE.Vector3(), life: 0, maxLife: 0.4 });
    }
    this.cursor = 0;
  }

  emit(pos, vel, color = 0xffbe3b, life = 0.35) {
    const p = this.items[this.cursor];
    this.cursor = (this.cursor + 1) % this.items.length;
    p.mesh.position.copy(pos);
    p.mesh.material.color.setHex(color);
    p.mesh.material.opacity = 1;
    p.mesh.visible = true;
    p.vel.copy(vel);
    p.life = life;
    p.maxLife = life;
  }

  update(dt) {
    for (const p of this.items) {
      if (p.life <= 0) continue;
      p.life -= dt;
      if (p.life <= 0) {
        p.mesh.visible = false;
        continue;
      }
      p.vel.y -= 14 * dt;
      p.mesh.position.addScaledVector(p.vel, dt);
      const t = p.life / p.maxLife;
      p.mesh.material.opacity = t;
      p.mesh.scale.setScalar(0.5 + 0.7 * t);
    }
  }
}

// ------------------------------------------------------------ Main game
const renderer = new THREE.WebGLRenderer({ antialias: true, powerPreference: "high-performance" });
renderer.setPixelRatio(Math.min(window.devicePixelRatio || 1, 2));
renderer.setSize(window.innerWidth, window.innerHeight);
renderer.shadowMap.enabled = true;
renderer.shadowMap.type = THREE.PCFSoftShadowMap;
renderer.toneMapping = THREE.ACESFilmicToneMapping;
document.body.appendChild(renderer.domElement);

const scene = new THREE.Scene();
const camera = new THREE.PerspectiveCamera(62, window.innerWidth / window.innerHeight, 0.25, 1600);
const audio = new SkateAudio();
const particles = new ParticlePool(scene, 140);
const skater = buildSkater();
scene.add(skater.root);

const collider = new CityCollider(THREE, 5);
let cityRoot = null;
let lightingRig = null;
let timeOfDay = params.get("time") ?? "day";
if (!TIME_ORDER.includes(timeOfDay)) timeOfDay = "day";

// HUD elements
const $ = (id) => document.getElementById(id);
const ui = {
  score: $("score"), best: $("best"), timer: $("timer"), rings: $("rings"),
  speed: $("speed"), surface: $("surface"), charge: $("charge"),
  trickName: $("trick-name"), trickPts: $("trick-pts"),
  balanceWrap: $("balance-wrap"), balanceLabel: $("balance-label"), balanceDot: $("balance-dot"),
  credits: $("credits"), overlay: $("overlay"), status: $("status"),
  runStats: $("run-stats"), cardActions: $("card-actions"),
  finalScore: $("final-score"), finalCombo: $("final-combo"), finalRings: $("final-rings"),
  btnPlay: $("btn-play"), btnFree: $("btn-free"), btnTime: $("btn-time"),
  btnMode: $("btn-mode"), btnMute: $("btn-mute"), btnReset: $("btn-reset"),
  btnCredits: $("btn-credits"),
};

// Game state
const state = {
  ready: false,
  playing: false,
  freeSkate: false,
  timeLeft: 90,
  score: 0,
  bestScore: Number(localStorage.getItem("limmat-line-best") || 0),
  bestCombo: 0,
  pos: new THREE.Vector3(0, 1, 0),
  vel: new THREE.Vector3(0, 0, 0),
  heading: -0.6, // radians, 0 = -Z (north)
  grounded: true,
  surface: "paving",
  groundNormal: new THREE.Vector3(0, 1, 0),
  crouch: 0,
  airTime: 0,
  airSpinAcc: 0,
  trickAnim: null, // { name, axis, duration, elapsed, completed }
  grinding: false,
  manual: false,
  balance: 0,
  balanceVel: 0,
  comboPts: 0,
  comboMult: 0,
  comboTricks: [],
  feedTimer: 0,
  feedKind: "",
  shake: 0,
  bailTimer: 0,
  spawnPos: new THREE.Vector3(0, 2, 0),
  spawnHeading: -0.6,
  rings: [],
  ringsCollected: 0,
  ramps: [],
};
ui.best.textContent = `Best: ${state.bestScore.toLocaleString()}`;

function applyLighting(nextTime) {
  timeOfDay = nextTime;
  if (lightingRig) scene.remove(lightingRig.group);
  lightingRig = createManyTownLighting(THREE, { timeOfDay, shadowExtent: 140 });
  scene.add(lightingRig.group);
  scene.background = lightingRig.haze.clone();
  scene.fog = new THREE.FogExp2(lightingRig.haze, 1 / (lightingRig.sight * 0.25));
  renderer.toneMappingExposure = lightingRig.exposure;
  if (cityRoot) applyManyTownMaterials(THREE, cityRoot, { timeOfDay });
  ui.btnTime.innerHTML = TIME_LABELS[timeOfDay];
}

// Pick a wide, sunny asphalt street spawn with clear sightline (e.g. Limmatquai)
// and scatter golden rings cleanly along open streets!
function populateCourse() {
  const spots = collider.roadSpots;
  // Measure how wide & wall-free a street is along `heading` for 40 m ahead.
  const scoreLine = (s, heading) => {
    const fx = -Math.sin(heading), fz = -Math.cos(heading);
    const rx = Math.cos(heading), rz = -Math.sin(heading);
    let score = 0;
    for (let dist = 4; dist <= 40; dist += 4) {
      const px = s.x + fx * dist, pz = s.z + fz * dist;
      const g = collider.sampleGround(px, pz, s.y + 4);
      if (!g || Math.abs(g.y - s.y) > 5.0) return -1e6;
      const probePos = { x: px, y: g.y, z: pz };
      const probeVel = { x: fx, y: 0, z: fz };
      if (collider.resolveWall(probePos, probeVel, 3.0)) return -1e6;
      score += g.kind === "asphalt" ? 5 : g.kind === "paving" ? 2 : 0.2;
      // Reward wide open boulevards (check 4 m to left and right for openness / river).
      for (const side of [-4, 4]) {
        const sx = px + rx * side, sz = pz + rz * side;
        const sg = collider.sampleGround(sx, sz, s.y + 4);
        const sw = collider.sampleWater(sx, sz);
        if (sg && (sg.kind === "asphalt" || sg.kind === "paving")) score += 1.2;
        if (sw !== null) score += 2.0; // Bonus for scenic waterfront boulevard!
      }
    }
    return score;
  };

  let bestSpawn = null;
  let bestHeading = 0;
  let bestScore = -Infinity;
  const asphaltSpots = spots.filter((s) => s.kind === "asphalt");
  const pool = asphaltSpots.length > 20 ? asphaltSpots : spots;
  const stride = Math.max(1, Math.floor(pool.length / 260));
  for (let i = 0; i < pool.length; i += stride) {
    const s = pool[i];
    const r = Math.hypot(s.x, s.z);
    if (r > 105) continue;
    for (let k = 0; k < 12; k++) {
      const h = (k / 12) * Math.PI * 2;
      const ahead = scoreLine(s, h);
      if (ahead < 0) continue;
      const sc = ahead - r * 0.06;
      if (sc > bestScore) {
        bestScore = sc;
        bestSpawn = s;
        bestHeading = h;
      }
    }
  }
  if (bestSpawn) {
    state.spawnPos.set(bestSpawn.x, bestSpawn.y + 0.05, bestSpawn.z);
    state.spawnHeading = bestHeading;
  } else {
    const g = collider.sampleGround(0, 0);
    state.spawnPos.set(0, (g?.y ?? 0) + 0.1, 0);
    state.spawnHeading = 0;
  }

  // Place 16 golden checkpoint rings: first 3 directly along the opening boulevard!
  const ringGeo = new THREE.TorusGeometry(1.15, 0.12, 10, 24);
  const ringMat = new THREE.MeshStandardMaterial({
    color: 0xffbe3b, emissive: 0xff8c1a, emissiveIntensity: 0.65, roughness: 0.25, metalness: 0.75,
  });
  const chosen = [];
  const addRing = (x, y, z) => {
    const mesh = new THREE.Mesh(ringGeo, ringMat.clone());
    mesh.position.set(x, y + 1.55, z);
    mesh.castShadow = false;
    scene.add(mesh);
    chosen.push({ x, y: y + 1.55, z, mesh, collected: false });
  };
  const fx = -Math.sin(state.spawnHeading), fz = -Math.cos(state.spawnHeading);
  for (const dist of [14, 28, 42]) {
    const rx = state.spawnPos.x + fx * dist;
    const rz = state.spawnPos.z + fz * dist;
    const g = collider.sampleGround(rx, rz, state.spawnPos.y + 5);
    if (g && (g.kind === "asphalt" || g.kind === "paving")) addRing(rx, g.y, rz);
  }
  const sorted = [...pool].sort((a, b) => b.y - a.y);
  for (const s of sorted) {
    if (chosen.length >= 16) break;
    if (Math.hypot(s.x - state.spawnPos.x, s.z - state.spawnPos.z) < 12) continue;
    if (chosen.some((c) => Math.hypot(c.x - s.x, c.z - s.z) < 20)) continue;
    addRing(s.x, s.y, s.z);
  }
  state.rings = chosen;
}

function respawn() {
  state.pos.copy(state.spawnPos);
  state.vel.set(0, 0, 0);
  state.heading = state.spawnHeading;
  state.grounded = true;
  state.grinding = false;
  state.manual = false;
  state.trickAnim = null;
  state.crouch = 0;
  state.bailTimer = 0;
  clearCombo(false);
  updateCamera(1);
}

function startRun(freeSkate) {
  audio.unlock();
  state.freeSkate = freeSkate;
  state.playing = true;
  state.timeLeft = 90;
  state.score = 0;
  state.bestCombo = 0;
  state.ringsCollected = 0;
  for (const r of state.rings) {
    r.collected = false;
    r.mesh.visible = true;
  }
  ui.btnMode.innerHTML = freeSkate ? '♾<span class="txt"> Free</span>' : '⏱<span class="txt"> Timed</span>';
  ui.overlay.classList.add("hidden");
  respawn();
  syncHud();
}

function finishRun() {
  state.playing = false;
  bankCombo();
  if (state.score > state.bestScore) {
    state.bestScore = state.score;
    localStorage.setItem("limmat-line-best", String(state.bestScore));
  }
  ui.best.textContent = `Best: ${state.bestScore.toLocaleString()}`;
  ui.finalScore.textContent = state.score.toLocaleString();
  ui.finalCombo.textContent = state.bestCombo.toLocaleString();
  ui.finalRings.textContent = `${state.ringsCollected}/${state.rings.length}`;
  ui.status.textContent = "Time's up! Ready for another line down Zürich?";
  ui.runStats.style.display = "grid";
  ui.cardActions.style.display = "flex";
  ui.overlay.classList.remove("hidden");
}

// ------------------------------------------------------------ Trick & combo engine
function addTrick(name, pts) {
  state.comboPts += pts;
  state.comboMult += 1;
  state.comboTricks.push(name);
  if (state.comboTricks.length > 5) state.comboTricks.shift();
  state.feedKind = "";
  state.feedTimer = 2.2;
  showFeed(state.comboTricks.join(" + "), `${state.comboPts} × ${state.comboMult}`);
}

function bankCombo() {
  if (state.comboPts <= 0) return;
  const total = state.comboPts * Math.max(1, state.comboMult);
  state.score += total;
  if (total > state.bestCombo) state.bestCombo = total;
  if (state.score > state.bestScore) {
    state.bestScore = state.score;
    localStorage.setItem("limmat-line-best", String(state.bestScore));
    ui.best.textContent = `Best: ${state.bestScore.toLocaleString()}`;
  }
  state.feedKind = "banked";
  state.feedTimer = 1.8;
  showFeed(state.comboTricks.join(" + "), `+${total.toLocaleString()}!`);
  state.comboPts = 0;
  state.comboMult = 0;
  state.comboTricks = [];
}

function clearCombo(bailed) {
  if (bailed && state.comboPts > 0) {
    audio.playBail();
    state.shake = 0.55;
    state.bailTimer = 0.85;
    state.feedKind = "bailed";
    state.feedTimer = 1.6;
    showFeed("BAILED!", `Lost ${(state.comboPts * Math.max(1, state.comboMult)).toLocaleString()} pts`);
  }
  state.comboPts = 0;
  state.comboMult = 0;
  state.comboTricks = [];
}

function showFeed(title, pts) {
  ui.trickName.textContent = title;
  ui.trickName.className = `trick-name ${state.feedKind}`;
  ui.trickPts.textContent = pts;
}

// ------------------------------------------------------------ Input
const keys = new Set();
window.addEventListener("keydown", (e) => {
  if (["Space", "ArrowUp", "ArrowDown", "ArrowLeft", "ArrowRight"].includes(e.code)) e.preventDefault();
  audio.unlock();
  const fresh = !keys.has(e.code);
  keys.add(e.code);

  if (!fresh) return;
  if (e.code === "KeyT") {
    applyLighting(TIME_ORDER[(TIME_ORDER.indexOf(timeOfDay) + 1) % TIME_ORDER.length]);
  } else if (e.code === "KeyR" && state.ready) {
    respawn();
  } else if (e.code === "KeyM") {
    audio.setMuted(!audio.muted);
    ui.btnMute.textContent = audio.muted ? "🔇" : "🔊";
  } else if (state.playing && !state.grounded && !state.grinding && state.bailTimer <= 0) {
    if ((e.code === "KeyJ" || e.code === "Digit1") && !state.trickAnim) {
      state.trickAnim = { name: "Kickflip", axis: "z", turns: 1, duration: 0.42, elapsed: 0, pts: 250 };
      audio.playTrick();
    } else if ((e.code === "KeyK" || e.code === "Digit2") && !state.trickAnim) {
      state.trickAnim = { name: "360 Shuvit", axis: "y", turns: 1, duration: 0.46, elapsed: 0, pts: 350 };
      audio.playTrick();
    } else if ((e.code === "KeyL" || e.code === "Digit3") && !state.trickAnim) {
      state.trickAnim = { name: "Backflip", axis: "bodyX", turns: 1, duration: 0.62, elapsed: 0, pts: 650 };
      audio.playTrick();
    }
  }
});

window.addEventListener("keyup", (e) => {
  keys.delete(e.code);
  if (e.code === "Space") triggerOllieRelease();
});

ui.btnPlay.onclick = () => startRun(false);
ui.btnFree.onclick = () => startRun(true);
ui.btnTime.onclick = () => applyLighting(TIME_ORDER[(TIME_ORDER.indexOf(timeOfDay) + 1) % TIME_ORDER.length]);
ui.btnMode.onclick = () => { if (state.ready) startRun(!state.freeSkate); };
ui.btnMute.onclick = () => {
  audio.setMuted(!audio.muted);
  ui.btnMute.textContent = audio.muted ? "🔇" : "🔊";
};
ui.btnReset.onclick = () => { if (state.ready) respawn(); };
ui.btnCredits.onclick = () => ui.credits.classList.toggle("open");

// Touch controls for phones & tablets
function triggerOllieRelease() {
  if (!state.playing || (!state.grounded && !state.grinding) || state.bailTimer > 0) return;
  const power = 0.45 + 0.55 * state.crouch;
  state.vel.y = 6.4 + power * 4.6;
  state.grounded = false;
  state.grinding = false;
  state.manual = false;
  state.crouch = 0;
  state.airTime = 0;
  state.airSpinAcc = 0;
  audio.playOllie(power);
  for (let i = 0; i < 8; i++) {
    particles.emit(
      state.pos.clone().add(new THREE.Vector3(0, 0.1, 0)),
      new THREE.Vector3((Math.random() - 0.5) * 3, Math.random() * 2.5, (Math.random() - 0.5) * 3),
      0xd8d8d0, 0.28,
    );
  }
}

let flipCycle = 0;
const FLIPS = [
  { name: "Kickflip", axis: "z", turns: 1, duration: 0.42, pts: 250 },
  { name: "360 Shuvit", axis: "y", turns: 1, duration: 0.46, pts: 350 },
  { name: "Backflip", axis: "bodyX", turns: 1, duration: 0.62, pts: 650 },
];
function bindHold(id, code, onRelease) {
  const el = $(id);
  if (!el) return;
  const down = (e) => {
    e.preventDefault();
    audio.unlock();
    keys.add(code);
    el.classList.add("active");
  };
  const up = (e) => {
    e.preventDefault();
    if (!keys.has(code)) return;
    keys.delete(code);
    el.classList.remove("active");
    if (onRelease) onRelease();
  };
  el.addEventListener("pointerdown", down);
  el.addEventListener("pointerup", up);
  el.addEventListener("pointercancel", up);
  el.addEventListener("pointerleave", up);
}
bindHold("t-left", "KeyA");
bindHold("t-right", "KeyD");
bindHold("t-push", "KeyW");
bindHold("t-grind", "KeyE");
bindHold("t-ollie", "Space", triggerOllieRelease);
const flipBtn = $("t-flip");
if (flipBtn) {
  flipBtn.addEventListener("pointerdown", (e) => {
    e.preventDefault();
    audio.unlock();
    flipBtn.classList.add("active");
    if (state.playing && !state.grounded && !state.grinding && !state.trickAnim && state.bailTimer <= 0) {
      const f = FLIPS[flipCycle++ % FLIPS.length];
      state.trickAnim = { ...f, elapsed: 0 };
      audio.playTrick();
    }
  });
  const endFlip = () => flipBtn.classList.remove("active");
  flipBtn.addEventListener("pointerup", endFlip);
  flipBtn.addEventListener("pointercancel", endFlip);
}

// ------------------------------------------------------------ Physics step
const forward = new THREE.Vector3();
const right = new THREE.Vector3();

function stepPhysics(dt) {
  if (!state.playing) return;

  if (!state.freeSkate) {
    state.timeLeft = Math.max(0, state.timeLeft - dt);
    if (state.timeLeft <= 0) {
      finishRun();
      return;
    }
  }

  if (state.bailTimer > 0) {
    state.bailTimer -= dt;
    state.vel.multiplyScalar(Math.max(0, 1 - 4.5 * dt));
    state.pos.addScaledVector(state.vel, dt);
    const g = collider.sampleGround(state.pos.x, state.pos.z, state.pos.y + 1.5);
    if (g) state.pos.y = g.y;
    return;
  }

  const push = keys.has("KeyW") || keys.has("ArrowUp");
  const brake = keys.has("KeyS") || keys.has("ArrowDown");
  const left = keys.has("KeyA") || keys.has("ArrowLeft");
  const turnR = keys.has("KeyD") || keys.has("ArrowRight");
  const wantGrind = keys.has("KeyE") || keys.has("ShiftLeft") || keys.has("ShiftRight");
  const charging = keys.has("Space");

  forward.set(-Math.sin(state.heading), 0, -Math.cos(state.heading));
  right.set(Math.cos(state.heading), 0, -Math.sin(state.heading));

  const horizSpeed = Math.hypot(state.vel.x, state.vel.z);

  if (state.grinding) {
    // Grind balance mini-game + sparks!
    const steer = (turnR ? 1 : 0) - (left ? 1 : 0);
    state.balanceVel += (steer * 2.6 + (Math.random() - 0.5) * 1.8 + state.balance * 1.2) * dt;
    state.balance += state.balanceVel * dt;
    state.balanceVel *= 0.92;
    state.comboPts += Math.round(90 * dt);
    state.pos.addScaledVector(state.vel, dt);
    const edge = collider.findGrindEdge(state.pos.x, state.pos.y, state.pos.z, 2.0);
    if (!edge || !wantGrind || Math.abs(state.balance) > 1.05 || horizSpeed < 2.2) {
      const bailed = Math.abs(state.balance) > 1.05;
      state.grinding = false;
      if (bailed) clearCombo(true);
    } else {
      state.pos.y = THREE.MathUtils.lerp(state.pos.y, edge.y, 12 * dt);
      particles.emit(
        state.pos.clone().add(new THREE.Vector3(0, 0.08, 0)),
        new THREE.Vector3(-state.vel.x * 0.25 + (Math.random() - 0.5) * 2.5, 1.5 + Math.random() * 2.2, -state.vel.z * 0.25 + (Math.random() - 0.5) * 2.5),
        0xffd060, 0.25,
      );
    }
  } else if (state.grounded) {
    // Carve steering
    const steer = (left ? 1 : 0) - (turnR ? 1 : 0);
    const turnRate = state.manual ? 2.0 : 2.35 - Math.min(0.85, horizSpeed * 0.025);
    state.heading += steer * turnRate * dt;
    forward.set(-Math.sin(state.heading), 0, -Math.cos(state.heading));

    // Align horizontal velocity smoothly toward deck heading (carve grip!)
    const speed = Math.hypot(state.vel.x, state.vel.z);
    let forwardSpeed = state.vel.x * forward.x + state.vel.z * forward.z;
    if (push) forwardSpeed += (forwardSpeed < 12 ? 15.5 : 8.5) * dt;
    if (brake && !state.manual) forwardSpeed -= 14.0 * dt;

    // Real gravity downhill slope acceleration!
    const slopePush = (state.groundNormal.x * forward.x + state.groundNormal.z * forward.z) * 22.0;
    forwardSpeed += slopePush * dt;

    // Surface rolling drag (asphalt fast, paving medium, grass slow)
    const drag = state.surface === "grass" || state.surface === "land" ? 2.6 : state.surface === "paving" ? 0.55 : 0.34;
    forwardSpeed *= Math.max(0, 1 - drag * dt);
    forwardSpeed = THREE.MathUtils.clamp(forwardSpeed, -4, 29);

    const grip = Math.min(1, 8.5 * dt);
    state.vel.x = THREE.MathUtils.lerp(state.vel.x, forward.x * forwardSpeed, grip);
    state.vel.z = THREE.MathUtils.lerp(state.vel.z, forward.z * forwardSpeed, grip);
    state.vel.y = 0;

    // Ollie crouch charge
    state.crouch = charging ? Math.min(1, state.crouch + 2.2 * dt) : Math.max(0, state.crouch - 6 * dt);

    // Manual balancing if holding S while already in a combo
    if (state.manual) {
      if (!brake || speed < 2.2) {
        state.manual = false;
        bankCombo();
      } else {
        state.comboPts += Math.round(55 * dt);
        state.balanceVel += ((turnR ? 1 : 0) - (left ? 1 : 0) + (Math.random() - 0.5) * 1.1) * 1.8 * dt;
        state.balance += state.balanceVel * dt;
        if (Math.abs(state.balance) > 1.05) {
          state.manual = false;
          clearCombo(true);
        }
      }
    } else if (state.comboPts > 0) {
      bankCombo();
    }

    // Move & follow real Zürich terrain!
    state.pos.x += state.vel.x * dt;
    state.pos.z += state.vel.z * dt;
    collider.resolveWall(state.pos, state.vel);

    const ground = collider.sampleGround(state.pos.x, state.pos.z, state.pos.y + 1.25);
    if (ground && state.pos.y - ground.y < 0.75) {
      state.pos.y = ground.y;
      state.groundNormal.set(ground.nx, ground.ny, ground.nz);
      state.surface = ground.kind;
    } else {
      // Dropped off stairs / ledge / terrace -> airborne!
      state.grounded = false;
      state.airTime = 0;
      state.airSpinAcc = 0;
    }
  } else {
    // Airborne!
    state.airTime += dt;
    const spin = (left ? 1 : 0) - (turnR ? 1 : 0);
    const spinDelta = spin * 5.2 * dt;
    state.heading += spinDelta;
    state.airSpinAcc += Math.abs(spinDelta);

    // Update active trick animation
    if (state.trickAnim) {
      state.trickAnim.elapsed += dt;
      if (state.trickAnim.elapsed >= state.trickAnim.duration) {
        addTrick(state.trickAnim.name, state.trickAnim.pts);
        state.trickAnim = null;
      }
    }

    state.vel.y -= 21.0 * dt;
    state.pos.addScaledVector(state.vel, dt);
    collider.resolveWall(state.pos, state.vel);

    // Check grind snap onto nearby kerb!
    if (wantGrind && state.vel.y < 2.5) {
      const edge = collider.findGrindEdge(state.pos.x, state.pos.y, state.pos.z, 1.85);
      if (edge) {
        state.grinding = true;
        state.trickAnim = null;
        state.balance = 0;
        state.balanceVel = 0;
        state.pos.set(edge.x, edge.y, edge.z);
        const speed = Math.max(7.5, Math.hypot(state.vel.x, state.vel.z));
        const dot = state.vel.x * edge.dirX + state.vel.z * edge.dirZ >= 0 ? 1 : -1;
        state.vel.set(edge.dirX * dot * speed, 0, edge.dirZ * dot * speed);
        state.heading = Math.atan2(-state.vel.x, -state.vel.z);
        addTrick("50-50 Kerb Grind", 300);
        return;
      }
    }

    // Landing check
    const ground = collider.sampleGround(state.pos.x, state.pos.z, state.pos.y + 0.6);
    if (ground && state.pos.y <= ground.y && state.vel.y <= 0) {
      state.pos.y = ground.y;
      state.groundNormal.set(ground.nx, ground.ny, ground.nz);
      state.surface = ground.kind;
      state.grounded = true;
      const bigDrop = state.vel.y < -11.5;
      state.vel.y = 0;

      // Award spin bonus
      const spins180 = Math.floor(state.airSpinAcc / (Math.PI * 0.85));
      if (spins180 >= 1) addTrick(`${spins180 * 180}° Spin`, spins180 * 180);
      if (bigDrop) addTrick("Big Drop", 250);

      if (state.trickAnim && state.trickAnim.elapsed < state.trickAnim.duration * 0.78) {
        // Landed mid-flip -> bail!
        state.trickAnim = null;
        clearCombo(true);
      } else {
        state.trickAnim = null;
        audio.playLand(bigDrop);
        if (bigDrop) state.shake = 0.28;
        if (brake && state.comboPts > 0 && horizSpeed > 2.5) {
          state.manual = true;
          state.balance = 0;
          state.balanceVel = 0;
          addTrick("Manual", 150);
        } else {
          bankCombo();
        }
      }
    }
  }

  // Water splash / out-of-bounds respawn
  const waterY = collider.sampleWater(state.pos.x, state.pos.z);
  if ((waterY !== null && state.pos.y < waterY + 0.15) || state.pos.y < collider.bounds.min.y - 12) {
    clearCombo(true);
    showFeed("SPLASH! LIMMAT RIVER", "Respawning on dry street…");
    state.feedKind = "bailed";
    state.feedTimer = 1.6;
    respawn();
    return;
  }

  // Keep inside exported area cleanly with soft rebound
  const pad = 4;
  if (state.pos.x < collider.bounds.min.x + pad || state.pos.x > collider.bounds.max.x - pad ||
      state.pos.z < collider.bounds.min.z + pad || state.pos.z > collider.bounds.max.z - pad) {
    state.pos.x = THREE.MathUtils.clamp(state.pos.x, collider.bounds.min.x + pad, collider.bounds.max.x - pad);
    state.pos.z = THREE.MathUtils.clamp(state.pos.z, collider.bounds.min.z + pad, collider.bounds.max.z - pad);
    state.vel.x *= -0.5;
    state.vel.z *= -0.5;
    state.heading += Math.PI;
  }

  // Golden ring pickups!
  for (const r of state.rings) {
    if (r.collected) continue;
    const d = Math.hypot(r.x - state.pos.x, (r.y - (state.pos.y + 0.9)) * 0.7, r.z - state.pos.z);
    if (d < 2.2) {
      r.collected = true;
      r.mesh.visible = false;
      state.ringsCollected++;
      if (!state.freeSkate) state.timeLeft = Math.min(120, state.timeLeft + 6);
      // Speed boost!
      state.vel.x += forward.x * 4.5;
      state.vel.z += forward.z * 4.5;
      addTrick("Limmat Ring +6s", 400);
      audio.playRing(state.comboMult);
      for (let i = 0; i < 16; i++) {
        particles.emit(
          new THREE.Vector3(r.x, r.y, r.z),
          new THREE.Vector3((Math.random() - 0.5) * 7, 2 + Math.random() * 4, (Math.random() - 0.5) * 7),
          0xffbe3b, 0.55,
        );
      }
      if (state.ringsCollected === state.rings.length) {
        addTrick("ALL RINGS CLEARED!", 2500);
        // Respawn rings for endless scoring!
        for (const ring of state.rings) { ring.collected = false; ring.mesh.visible = true; }
      }
    }
  }

  audio.updateRoll(horizSpeed, state.grounded, state.grinding, state.surface);
}

// ------------------------------------------------------------ Skater visuals & camera
const camTarget = new THREE.Vector3();
const camDesired = new THREE.Vector3();

function updateSkaterVisuals(dt, time) {
  skater.root.position.copy(state.pos);
  skater.root.rotation.set(0, state.heading, 0);

  const steer = (keys.has("KeyA") || keys.has("ArrowLeft") ? 1 : 0) - (keys.has("KeyD") || keys.has("ArrowRight") ? 1 : 0);
  const speed = Math.hypot(state.vel.x, state.vel.z);

  // Spin wheels
  for (const w of skater.wheels) w.rotation.x -= speed * dt * 6;

  // Crouch + lean + manual tilt + trick spin!
  skater.body.position.y = 0.11 - state.crouch * 0.22;
  skater.body.rotation.set(0, 0, steer * 0.18);
  skater.boardPivot.rotation.set(state.manual ? 0.26 : 0, 0, steer * 0.12);

  if (state.bailTimer > 0) {
    skater.body.rotation.x = Math.PI * 0.45;
    skater.boardPivot.rotation.z = Math.PI;
  } else if (state.trickAnim) {
    const t = Math.min(1, state.trickAnim.elapsed / state.trickAnim.duration);
    const angle = t * Math.PI * 2 * state.trickAnim.turns;
    if (state.trickAnim.axis === "z") skater.boardPivot.rotation.z = angle;
    else if (state.trickAnim.axis === "y") skater.boardPivot.rotation.y = angle;
    else if (state.trickAnim.axis === "bodyX") skater.body.rotation.x = -angle;
  }

  // Arms balance wave during grind/manual
  const wave = state.grinding || state.manual ? Math.sin(time * 10) * 0.25 + state.balance * 0.5 : 0;
  skater.armL.rotation.z = -0.35 + wave;
  skater.armR.rotation.z = 0.35 + wave;

  // Rotate golden rings
  for (const r of state.rings) {
    if (!r.collected) r.mesh.rotation.y = time * 1.8;
  }
}

function updateCamera(alpha) {
  const speed = Math.hypot(state.vel.x, state.vel.z);
  const backX = Math.sin(state.heading);
  const backZ = Math.cos(state.heading);
  const dist = 6.2 + Math.min(2.6, speed * 0.1);
  const height = 3.1 + (state.grounded ? 0 : 0.7);
  camDesired.set(state.pos.x + backX * dist, state.pos.y + height, state.pos.z + backZ * dist);
  camera.position.lerp(camDesired, alpha);
  if (state.shake > 0.01) {
    camera.position.x += (Math.random() - 0.5) * state.shake;
    camera.position.y += (Math.random() - 0.5) * state.shake;
    state.shake *= 0.86;
  }
  camTarget.set(state.pos.x - backX * 4.5, state.pos.y + 1.35, state.pos.z - backZ * 4.5);
  camera.lookAt(camTarget);
  const targetFov = 62 + Math.min(18, speed * 0.7);
  if (Math.abs(camera.fov - targetFov) > 0.1) {
    camera.fov = THREE.MathUtils.lerp(camera.fov, targetFov, 0.12);
    camera.updateProjectionMatrix();
  }
}

function syncHud(dt = 0) {
  ui.score.textContent = state.score.toLocaleString();
  const speedKmh = Math.round(Math.hypot(state.vel.x, state.vel.z) * 3.6);
  ui.speed.textContent = String(speedKmh);
  ui.surface.textContent = state.grinding ? "⚡ grinding" : state.manual ? "⚖ manual" : state.grounded ? state.surface : "airborne";
  ui.charge.style.width = `${Math.round(state.crouch * 100)}%`;
  ui.rings.textContent = `Rings ${state.ringsCollected} / ${state.rings.length}`;

  if (state.freeSkate) {
    ui.timer.textContent = "FREE";
    ui.timer.classList.remove("low");
  } else {
    const secs = Math.ceil(state.timeLeft);
    const m = String(Math.floor(secs / 60)).padStart(2, "0");
    const s = String(secs % 60).padStart(2, "0");
    ui.timer.textContent = `${m}:${s}`;
    ui.timer.classList.toggle("low", secs <= 15);
  }

  const showBal = state.grinding || state.manual;
  ui.balanceWrap.classList.toggle("show", showBal);
  if (showBal) {
    ui.balanceLabel.textContent = state.grinding ? "GRIND BALANCE" : "MANUAL BALANCE";
    ui.balanceDot.style.left = `${50 + THREE.MathUtils.clamp(state.balance, -1, 1) * 46}%`;
  }

  if (state.feedTimer > 0) {
    state.feedTimer -= dt;
    if (state.feedTimer <= 0 && state.comboPts === 0) showFeed("", "");
  }
}

// ------------------------------------------------------------ Load exported map
async function init() {
  applyLighting(timeOfDay);
  try {
    const loader = new GLTFLoader();
    const gltf = await loader.loadAsync(`${MAP_DIR}/area.glb`, (ev) => {
      if (ev.total > 0) {
        const pct = Math.min(100, Math.round((ev.loaded / ev.total) * 100));
        ui.status.innerHTML = `Loading real 3D Zürich streets from <strong>many.town</strong>… ${pct}%`;
      } else if (ev.loaded > 0) {
        const mb = (ev.loaded / 1e6).toFixed(1);
        ui.status.innerHTML = `Loading real 3D Zürich streets from <strong>many.town</strong>… ${mb} MB`;
      }
    });
    cityRoot = gltf.scene;
    applyManyTownMaterials(THREE, cityRoot, { timeOfDay });
    scene.add(cityRoot);

    collider.addScene(cityRoot);
    populateCourse();

    let creditsDoc = null;
    try {
      const res = await fetch(`${MAP_DIR}/credits.json`);
      if (res.ok) creditsDoc = await res.json();
    } catch {}
    const creditsText = formatCredits(creditsDoc ?? gltf.asset?.extras?.manyTown);
    ui.credits.innerHTML = `${creditsText} · <a href="https://many.town" target="_blank" rel="noopener">many.town</a>`;

    state.ready = true;
    respawn();
    ui.status.innerHTML =
      "Carve downhill through real 3D <strong>many.town</strong> streets! Chain Kickflips (<kbd>J</kbd>), 360 Shuvits (<kbd>K</kbd>), Backflips (<kbd>L</kbd>), Kerb Grinds (<kbd>E</kbd>) &amp; Golden Rings.";
    ui.cardActions.style.display = "flex";
    if (params.get("autostart") === "1") startRun(params.get("free") === "1");
  } catch (err) {
    console.error(err);
    ui.status.innerHTML =
      `Could not load <code>${MAP_DIR}/area.glb</code>. Export an area from <strong>many.town</strong> first:
      <code>cargo run --release -p map-export --bin many-town-export -- glb --lat 47.3701 --lon 8.5441 --radius 180 --out examples/skate/map</code>
      Then serve the repository root over HTTP and open <code>/examples/skate/</code>.`;
  }
}

window.addEventListener("resize", () => {
  camera.aspect = window.innerWidth / window.innerHeight;
  camera.updateProjectionMatrix();
  renderer.setSize(window.innerWidth, window.innerHeight);
});

// Expose lightweight inspection handle for automated tests & debugging.
window.__SKATE__ = {
  state,
  applyLighting,
  startRun,
  collider,
  setCamera: (pos, lookAt) => {
    camera.position.set(...pos);
    camera.lookAt(...lookAt);
    renderer.render(scene, camera);
  },
};

let last = performance.now();
function loop(now) {
  requestAnimationFrame(loop);
  const dt = Math.min(0.05, (now - last) / 1000);
  last = now;
  if (state.ready) {
    stepPhysics(dt);
    updateSkaterVisuals(dt, now * 0.001);
    particles.update(dt);
    updateCamera(Math.min(1, 8.5 * dt));
    syncHud(dt);
  }
  renderer.render(scene, camera);
}

init();
requestAnimationFrame(loop);
