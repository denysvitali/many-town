// many.town material library & lighting presets for Three.js (MIT).
// Calibrated to crates/map-render/src/shaders/tile.wgsl and crates/map-render/src/light.rs.
//
// Zero external dependencies: pass your project's `THREE` namespace.
//
//   import * as THREE from "three";
//   import { applyManyTownMaterials, createManyTownLighting, formatCredits } from "./materials.js";
//
//   const gltf = await loader.loadAsync("area.glb");
//   applyManyTownMaterials(THREE, gltf.scene, { timeOfDay: "day" });
//   scene.add(gltf.scene);
//   const lighting = createManyTownLighting(THREE, { timeOfDay: "day" });
//   scene.add(lighting.group);

/** Linear RGB base colours, roughness and metalness matching tile.wgsl. */
export const MATERIALS = {
  land: { color: [0.14, 0.16, 0.08], roughness: 0.92, metalness: 0.0 },
  grass: { color: [0.085, 0.145, 0.055], roughness: 0.90, metalness: 0.0 },
  woodland: { color: [0.055, 0.095, 0.036], roughness: 0.94, metalness: 0.0 },
  farmland: { color: [0.240, 0.225, 0.105], roughness: 0.90, metalness: 0.0 },
  sand: { color: [0.420, 0.349, 0.250], roughness: 0.85, metalness: 0.0 },
  rock: { color: [0.270, 0.262, 0.250], roughness: 0.88, metalness: 0.0 },
  water: { color: [0.015, 0.075, 0.105], roughness: 0.12, metalness: 0.05, opacity: 0.92, transparent: true, physical: true, clearcoat: 0.9, clearcoatRoughness: 0.08 },
  asphalt: { color: [0.097, 0.100, 0.106], roughness: 0.72, metalness: 0.0 },
  paving: { color: [0.257, 0.248, 0.233], roughness: 0.78, metalness: 0.0 },
  kerb: { color: [0.410, 0.383, 0.343], roughness: 0.78, metalness: 0.0 },
  gravel: { color: [0.355, 0.325, 0.280], roughness: 0.90, metalness: 0.0 },
  "paint-white": { color: [0.620, 0.620, 0.580], roughness: 0.60, metalness: 0.0, polygonOffset: true },
  "paint-yellow": { color: [0.680, 0.420, 0.075], roughness: 0.60, metalness: 0.0, polygonOffset: true },
  "paint-red": { color: [0.360, 0.085, 0.060], roughness: 0.62, metalness: 0.0, polygonOffset: true },
  facade: { color: [0.450, 0.420, 0.370], roughness: 0.82, metalness: 0.0 },
  wall: { color: [0.450, 0.420, 0.370], roughness: 0.84, metalness: 0.0 },
  "roof-tiles": { color: [0.360, 0.135, 0.075], roughness: 0.80, metalness: 0.0 },
  "roof-flat": { color: [0.270, 0.265, 0.255], roughness: 0.84, metalness: 0.0 },
  concrete: { color: [0.360, 0.350, 0.335], roughness: 0.86, metalness: 0.0 },
  rail: { color: [0.220, 0.210, 0.200], roughness: 0.35, metalness: 0.85 },
  ballast: { color: [0.215, 0.195, 0.175], roughness: 0.92, metalness: 0.0 },
  pitch: { color: [0.115, 0.235, 0.085], roughness: 0.88, metalness: 0.0 },
  "tunnel-lining": { color: [0.220, 0.215, 0.205], roughness: 0.88, metalness: 0.0 },
  metal: { color: [0.320, 0.330, 0.350], roughness: 0.38, metalness: 0.82 },
  translucent: { color: [0.300, 0.340, 0.360], roughness: 0.20, metalness: 0.10, opacity: 0.55, transparent: true, doubleSided: true },
};

/** Surface finish overrides matching map.proto Finish enum. */
export const FINISHES = {
  default: {},
  ashlar: { roughness: 0.86 },
  glass: { roughness: 0.08, metalness: 0.15, opacity: 0.78, transparent: true, physical: true, reflectivity: 0.95 },
  marble: { roughness: 0.22, metalness: 0.0, physical: true, clearcoat: 0.45, clearcoatRoughness: 0.2 },
  frosted: { roughness: 0.45, opacity: 0.82, transparent: true },
  timber: { roughness: 0.78 },
  "board-formed": { roughness: 0.85 },
  luminaire: { roughness: 0.30, emissive: [0.95, 0.85, 0.65], emissiveIntensityDay: 0.15, emissiveIntensityNight: 2.2 },
  "vertical-timber": { roughness: 0.78 },
  fabric: { roughness: 0.92, doubleSided: true },
  quay: { roughness: 0.85 },
  riprap: { roughness: 0.86 },
  cascade: { roughness: 0.15, opacity: 0.65, transparent: true, doubleSided: true },
  "wire-mesh": { roughness: 0.45, metalness: 0.75, opacity: 0.65, transparent: true, doubleSided: true },
  wood: { roughness: 0.76 },
  herringbone: { roughness: 0.80 },
  showcase: { roughness: 0.08, metalness: 0.12, opacity: 0.80, transparent: true, physical: true, emissive: [0.45, 0.40, 0.32], emissiveIntensityDay: 0.1, emissiveIntensityNight: 1.1 },
  backlit: { roughness: 0.25, emissive: [0.85, 0.82, 0.74], emissiveIntensityDay: 0.2, emissiveIntensityNight: 1.5 },
  tread: { roughness: 0.42, metalness: 0.80 },
  ribbed: { roughness: 0.42, metalness: 0.80 },
  "exposed-aggregate": { roughness: 0.82 },
  setts: { roughness: 0.80 },
  albedo: {}, // Keep the authored tint.
};

/** Lighting presets matching Light::DAY, Light::SUNSET and Light::NIGHT in crates/map-render/src/light.rs. */
export const LIGHTS = {
  day: {
    toward: [-0.69, 0.50, 0.53],
    sun: [2.12, 1.78, 1.40],
    sky: [0.235, 0.31, 0.45],
    ground: [0.30, 0.251, 0.192],
    haze: [0.27, 0.45, 0.71],
    sight: 8300,
    exposure: 1.0,
    lamps: 0.0,
  },
  sunset: {
    toward: [-0.964, 0.166, 0.207],
    sun: [2.32, 1.25, 0.56],
    sky: [0.161, 0.218, 0.329],
    ground: [0.155, 0.114, 0.094],
    haze: [0.36, 0.34, 0.42],
    sight: 7050,
    exposure: 1.15,
    lamps: 0.16,
  },
  night: {
    toward: [-0.45, 0.75, -0.48],
    sun: [0.10, 0.12, 0.16],
    sky: [0.072, 0.082, 0.106],
    ground: [0.024, 0.024, 0.028],
    haze: [0.010, 0.015, 0.027],
    sight: 6000,
    exposure: 1.0,
    lamps: 1.0,
  },
};

/** Parses a `many-town:<material>` or `many-town:<material>.<finish>` name or userData. */
export function parseMaterialTag(mat) {
  const meta = mat?.userData?.manyTown;
  if (meta?.material) {
    return { material: meta.material, finish: meta.finish ?? "default" };
  }
  const name = typeof mat === "string" ? mat : mat?.name ?? "";
  const stripped = name.startsWith("many-town:") ? name.slice("many-town:".length) : name;
  const [material, finish = "default"] = stripped.split(".");
  if (!MATERIALS[material]) return null;
  return { material, finish: FINISHES[finish] ? finish : "default" };
}

// Procedural tileable CanvasTexture cache (browser only; skipped cleanly in headless Node tests).
const textureCache = new WeakMap();

function makeCanvasTexture(THREE, size, repeatX, repeatY, drawFn, isColor = true) {
  if (typeof document === "undefined" || !THREE.CanvasTexture) return null;
  const canvas = document.createElement("canvas");
  canvas.width = size;
  canvas.height = size;
  const ctx = canvas.getContext("2d");
  if (!ctx) return null;
  drawFn(ctx, size);
  const tex = new THREE.CanvasTexture(canvas);
  tex.wrapS = THREE.RepeatWrapping;
  tex.wrapT = THREE.RepeatWrapping;
  tex.repeat.set(repeatX, repeatY);
  if (isColor && THREE.SRGBColorSpace) tex.colorSpace = THREE.SRGBColorSpace;
  tex.anisotropy = 4;
  tex.needsUpdate = true;
  return tex;
}

function getProceduralTextures(THREE) {
  if (typeof document === "undefined" || !THREE.CanvasTexture) return null;
  if (textureCache.has(THREE)) return textureCache.get(THREE);
  // Deterministic PRNG for clean repeatable grain.
  let seed = 1337;
  const rand = () => ((seed = (seed * 1664525 + 1013904223) >>> 0) / 4294967296);

  // 1. European building facade: 4 window bays wide (10.4 m) × 4 storeys tall (12.8 m)
  const facadeMap = makeCanvasTexture(THREE, 512, 1 / 10.4, 1 / 12.8, (ctx, S) => {
    ctx.fillStyle = "#e8e4dc";
    ctx.fillRect(0, 0, S, S);
    // Subtle plaster grain & horizontal storey cornices
    for (let i = 0; i < 6000; i++) {
      const v = 215 + Math.floor(rand() * 28);
      ctx.fillStyle = `rgb(${v},${v - 2},${v - 6})`;
      ctx.fillRect(rand() * S, rand() * S, 2, 2);
    }
    const cols = 4, rows = 4;
    const cw = S / cols, rh = S / rows;
    for (let r = 0; r < rows; r++) {
      // Subtle floor cornice band
      ctx.fillStyle = "rgba(120,112,98,0.22)";
      ctx.fillRect(0, r * rh, S, 4);
      for (let c = 0; c < cols; c++) {
        const wx = c * cw + cw * 0.23;
        const wy = r * rh + rh * 0.19;
        const ww = cw * 0.54;
        const wh = rh * 0.62;
        // Recessed stone trim + sill
        ctx.fillStyle = "rgba(95,88,78,0.45)";
        ctx.fillRect(wx - 4, wy - 4, ww + 8, wh + 10);
        ctx.fillStyle = "#f2efe8";
        ctx.fillRect(wx - 5, wy + wh + 3, ww + 10, 5);
        // Dark reflective glass pane with subtle interior sky/room gradient
        const grad = ctx.createLinearGradient(wx, wy, wx, wy + wh);
        const tint = rand();
        grad.addColorStop(0, tint > 0.5 ? "#35495c" : "#2c3c4c");
        grad.addColorStop(0.55, "#1f2a36");
        grad.addColorStop(1, "#2a333c");
        ctx.fillStyle = grad;
        ctx.fillRect(wx, wy, ww, wh);
        // Crisp window frame & cross mullions
        ctx.strokeStyle = "rgba(235,232,225,0.78)";
        ctx.lineWidth = 3;
        ctx.strokeRect(wx + 1, wy + 1, ww - 2, wh - 2);
        ctx.lineWidth = 2;
        ctx.beginPath();
        ctx.moveTo(wx + ww * 0.5, wy);
        ctx.lineTo(wx + ww * 0.5, wy + wh);
        ctx.moveTo(wx, wy + wh * 0.38);
        ctx.lineTo(wx + ww, wy + wh * 0.38);
        ctx.stroke();
      }
    }
  });

  // Warm lit apartment windows for night/sunset emissive
  const facadeEmissive = makeCanvasTexture(THREE, 512, 1 / 10.4, 1 / 12.8, (ctx, S) => {
    ctx.fillStyle = "#000000";
    ctx.fillRect(0, 0, S, S);
    const cols = 4, rows = 4;
    const cw = S / cols, rh = S / rows;
    for (let r = 0; r < rows; r++) {
      for (let c = 0; c < cols; c++) {
        if (rand() < 0.42) continue;
        const wx = c * cw + cw * 0.25;
        const wy = r * rh + rh * 0.21;
        const ww = cw * 0.50;
        const wh = rh * 0.58;
        ctx.fillStyle = rand() > 0.25 ? "#ffd494" : "#d4e6ff";
        ctx.fillRect(wx, wy, ww, wh);
      }
    }
  });

  // 2. Scalloped roof tiles (2.4 m × 2.4 m)
  const roofTileMap = makeCanvasTexture(THREE, 256, 1 / 2.4, 1 / 2.4, (ctx, S) => {
    ctx.fillStyle = "#d8d0c8";
    ctx.fillRect(0, 0, S, S);
    const rows = 8, cols = 10;
    const rh = S / rows, cw = S / cols;
    for (let r = 0; r < rows; r++) {
      for (let c = 0; c < cols; c++) {
        const x = ((c + (r % 2) * 0.5) * cw) % S;
        const shade = 190 + Math.floor(rand() * 48);
        ctx.fillStyle = `rgb(${shade},${Math.floor(shade * 0.94)},${Math.floor(shade * 0.90)})`;
        ctx.fillRect(x, r * rh, cw - 1, rh - 2);
        ctx.fillStyle = "rgba(40,25,18,0.28)";
        ctx.fillRect(x, (r + 1) * rh - 3, cw, 3);
      }
    }
  });

  // 3. Asphalt aggregate grain (4 m × 4 m)
  const asphaltMap = makeCanvasTexture(THREE, 256, 1 / 4.0, 1 / 4.0, (ctx, S) => {
    ctx.fillStyle = "#d4d6da";
    ctx.fillRect(0, 0, S, S);
    for (let i = 0; i < 14000; i++) {
      const v = 165 + Math.floor(rand() * 70);
      ctx.fillStyle = `rgb(${v},${v},${v + 2})`;
      ctx.fillRect(rand() * S, rand() * S, 2, 2);
    }
  });

  // 4. Zürich stone paving / cobbles (2.5 m × 2.5 m)
  const pavingMap = makeCanvasTexture(THREE, 256, 1 / 2.5, 1 / 2.5, (ctx, S) => {
    ctx.fillStyle = "#9e9a92";
    ctx.fillRect(0, 0, S, S);
    const rows = 8, cols = 6;
    const rh = S / rows, cw = S / cols;
    for (let r = 0; r < rows; r++) {
      const off = (r % 2) * (cw * 0.5);
      for (let c = -1; c <= cols; c++) {
        const v = 200 + Math.floor(rand() * 38);
        ctx.fillStyle = `rgb(${v},${v - 2},${v - 5})`;
        ctx.fillRect(c * cw + off + 2, r * rh + 2, cw - 4, rh - 4);
      }
    }
  });

  // 5. Organic grass / turf (6 m × 6 m)
  const grassMap = makeCanvasTexture(THREE, 256, 1 / 6.0, 1 / 6.0, (ctx, S) => {
    ctx.fillStyle = "#cfd8c0";
    ctx.fillRect(0, 0, S, S);
    for (let i = 0; i < 10000; i++) {
      const g = 175 + Math.floor(rand() * 65);
      ctx.fillStyle = `rgb(${Math.floor(g * 0.86)},${g},${Math.floor(g * 0.78)})`;
      ctx.fillRect(rand() * S, rand() * S, 3, 3);
    }
  });

  // 6. Stone / plaster wall courses (4 m × 4 m)
  const wallMap = makeCanvasTexture(THREE, 256, 1 / 4.0, 1 / 4.0, (ctx, S) => {
    ctx.fillStyle = "#e2ded6";
    ctx.fillRect(0, 0, S, S);
    for (let i = 0; i < 6000; i++) {
      const v = 202 + Math.floor(rand() * 36);
      ctx.fillStyle = `rgb(${v},${v - 2},${v - 5})`;
      ctx.fillRect(rand() * S, rand() * S, 2, 2);
    }
    ctx.fillStyle = "rgba(80,74,66,0.14)";
    for (let r = 0; r < 6; r++) ctx.fillRect(0, (r * S) / 6, S, 2);
  });

  const maps = { facadeMap, facadeEmissive, roofTileMap, asphaltMap, pavingMap, grassMap, wallMap };
  textureCache.set(THREE, maps);
  return maps;
}

/** Creates a calibrated Three.js material for `(material, finish)`. */
export function createMaterial(THREE, material, finish = "default", options = {}) {
  const base = MATERIALS[material] ?? MATERIALS.land;
  const over = FINISHES[finish] ?? {};
  const merged = { ...base, ...over };
  const preset = LIGHTS[options.timeOfDay ?? "day"] ?? LIGHTS.day;
  const useVertexColors = options.vertexColors ?? true;
  const textures = options.textures !== false ? getProceduralTextures(THREE) : null;

  const params = {
    name: finish === "default" ? `many-town:${material}` : `many-town:${material}.${finish}`,
    color: useVertexColors ? new THREE.Color(1, 1, 1) : new THREE.Color().setRGB(...merged.color),
    vertexColors: useVertexColors,
    roughness: merged.roughness,
    metalness: merged.metalness ?? 0.0,
    transparent: Boolean(merged.transparent),
    opacity: merged.opacity ?? 1.0,
    side: merged.doubleSided ? THREE.DoubleSide : THREE.FrontSide,
  };
  if (textures) {
    if (material === "facade" && finish === "default") {
      params.map = textures.facadeMap;
      if (preset.lamps > 0.05) {
        params.emissive = new THREE.Color(1, 0.92, 0.78);
        params.emissiveMap = textures.facadeEmissive;
        params.emissiveIntensity = preset.lamps * 1.1;
      }
    } else if (material === "roof-tiles") {
      params.map = textures.roofTileMap;
    } else if (material === "asphalt") {
      params.map = textures.asphaltMap;
    } else if (material === "paving" || material === "kerb") {
      params.map = textures.pavingMap;
    } else if (material === "grass" || material === "land" || material === "woodland" || material === "pitch") {
      params.map = textures.grassMap;
    } else if ((material === "wall" || material === "concrete") && finish === "default") {
      params.map = textures.wallMap;
    } else if (finish === "ashlar" || finish === "quay") {
      params.map = textures.wallMap;
    }
  }
  if (merged.polygonOffset) {
    params.polygonOffset = true;
    params.polygonOffsetFactor = -1;
    params.polygonOffsetUnits = -1;
  }
  if (merged.emissive) {
    params.emissive = new THREE.Color().setRGB(...merged.emissive);
    const dayI = merged.emissiveIntensityDay ?? 0.1;
    const nightI = merged.emissiveIntensityNight ?? 1.5;
    params.emissiveIntensity = dayI + (nightI - dayI) * preset.lamps;
  }

  let out;
  if (merged.physical && THREE.MeshPhysicalMaterial) {
    if (merged.clearcoat != null) params.clearcoat = merged.clearcoat;
    if (merged.clearcoatRoughness != null) params.clearcoatRoughness = merged.clearcoatRoughness;
    if (merged.reflectivity != null) params.reflectivity = merged.reflectivity;
    out = new THREE.MeshPhysicalMaterial(params);
  } else {
    out = new THREE.MeshStandardMaterial(params);
  }
  out.userData = { manyTown: { material, finish } };
  return out;
}

/** Upgrades all `many-town:*` materials in a loaded glTF or 3D Tiles scene graph. */
export function applyManyTownMaterials(THREE, root, options = {}) {
  const cache = new Map();
  let replaced = 0;
  const upgrade = (mat, hasColorAttr) => {
    const tag = parseMaterialTag(mat);
    if (!tag) return mat;
    const key = `${tag.material}|${tag.finish}|${hasColorAttr ? 1 : 0}`;
    if (!cache.has(key)) {
      cache.set(key, createMaterial(THREE, tag.material, tag.finish, { ...options, vertexColors: hasColorAttr }));
    }
    replaced++;
    return cache.get(key);
  };
  root.traverse((obj) => {
    if (!obj.isMesh || !obj.material) return;
    const hasColor = Boolean(obj.geometry?.getAttribute?.("color"));
    if (Array.isArray(obj.material)) {
      obj.material = obj.material.map((m) => upgrade(m, hasColor));
    } else {
      obj.material = upgrade(obj.material, hasColor);
    }
    if (options.shadows !== false) {
      const tag = parseMaterialTag(Array.isArray(obj.material) ? obj.material[0] : obj.material);
      const isGround = tag && ["land", "grass", "woodland", "farmland", "sand", "rock", "water", "asphalt", "paving", "kerb", "gravel", "paint-white", "paint-yellow", "paint-red", "pitch", "ballast"].includes(tag.material);
      obj.receiveShadow = true;
      obj.castShadow = !isGround;
    }
  });
  return { replaced, materials: cache.size };
}

/** Creates a Three.js Group with sun/moon + sky/ground lights matching map-render. */
export function createManyTownLighting(THREE, options = {}) {
  const name = options.timeOfDay ?? "day";
  const preset = LIGHTS[name] ?? LIGHTS.day;
  const group = new THREE.Group();
  group.name = `many-town-lighting:${name}`;

  const [sx, sy, sz] = preset.sun;
  const sunIntensity = Math.max(sx, sy, sz);
  const sunColor = new THREE.Color().setRGB(
    sx / Math.max(sunIntensity, 1e-4),
    sy / Math.max(sunIntensity, 1e-4),
    sz / Math.max(sunIntensity, 1e-4),
  );
  const sun = new THREE.DirectionalLight(sunColor, sunIntensity * (options.sunScale ?? 1.4));
  const dist = options.sunDistance ?? 400;
  sun.position.set(preset.toward[0] * dist, preset.toward[1] * dist, preset.toward[2] * dist);
  if (options.shadows !== false) {
    sun.castShadow = true;
    const extent = options.shadowExtent ?? 250;
    sun.shadow.camera.left = -extent;
    sun.shadow.camera.right = extent;
    sun.shadow.camera.top = extent;
    sun.shadow.camera.bottom = -extent;
    sun.shadow.camera.near = 1;
    sun.shadow.camera.far = dist * 3;
    sun.shadow.mapSize.set(2048, 2048);
  }
  group.add(sun);

  const sky = new THREE.Color().setRGB(...preset.sky);
  const ground = new THREE.Color().setRGB(...preset.ground);
  const hemi = new THREE.HemisphereLight(sky, ground, options.hemiScale ?? 2.3);
  group.add(hemi);

  const haze = new THREE.Color().setRGB(...preset.haze);
  return { group, sun, hemi, haze, sight: preset.sight, exposure: preset.exposure };
}

function shortLicense(license) {
  if (!license) return "";
  if (license.includes("opendatacommons.org/licenses/odbl")) return "ODbL-1.0";
  if (license.includes("swisstopo.admin.ch")) return "swisstopo";
  if (license.includes("mapterhorn.com")) return "Mapterhorn";
  if (license.startsWith("http://") || license.startsWith("https://")) return "";
  return license;
}

/** Formats credits from `credits.json` or `gltf.asset.extras.manyTown.credits`. */
export function formatCredits(creditsOrDoc) {
  const list = Array.isArray(creditsOrDoc) ? creditsOrDoc : creditsOrDoc?.sources ?? creditsOrDoc?.credits ?? [];
  if (!list.length) {
    return "Map data © OpenStreetMap contributors (ODbL-1.0), many.town";
  }
  const seen = new Set();
  const parts = [];
  for (const s of list) {
    const label = s.credit || s.id || "";
    if (!label || seen.has(label)) continue;
    seen.add(label);
    const lic = shortLicense(s.license);
    parts.push(lic ? `${label} (${lic})` : label);
  }
  return `Map: ${parts.join(" · ")} via many.town`;
}
