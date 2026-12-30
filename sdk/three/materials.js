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
};

/** Lighting presets matching Light::DAY, Light::SUNSET and Light::NIGHT in crates/map-render/src/light.rs. */
export const LIGHTS = {
  day: {
    toward: [-0.405, 0.59, 0.698],
    sun: [1.90, 1.72, 1.50],
    sky: [0.253, 0.334, 0.465],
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

/** Creates a calibrated Three.js material for `(material, finish)`. */
export function createMaterial(THREE, material, finish = "default", options = {}) {
  const base = MATERIALS[material] ?? MATERIALS.land;
  const over = FINISHES[finish] ?? {};
  const merged = { ...base, ...over };
  const preset = LIGHTS[options.timeOfDay ?? "day"] ?? LIGHTS.day;
  const useVertexColors = options.vertexColors ?? true;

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
  const hemi = new THREE.HemisphereLight(sky, ground, options.hemiScale ?? 1.6);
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
