import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import * as materials from "../../sdk/three/materials.js";
import { carve, controls, move, RADIUS } from "./movement.js";
import { cameraEuler, createPose, deltaGeo, distanceM, ecef, headingTo, stepGeo, wrapAngleDeg } from "./geo.js";

test("game.js named imports exist in materials.js and geo.js", async () => {
  const src = readFileSync(new URL("./game.js", import.meta.url), "utf8");
  const geoMod = await import("./geo.js");
  for (const [, names, modPath] of src.matchAll(/import\s*\{([^}]+)\}\s*from\s*"([^"]+)"/g)) {
    const mod = modPath.endsWith("materials.js") ? materials : modPath.endsWith("geo.js") ? geoMod : null;
    if (!mod) continue;
    for (const raw of names.split(",")) {
      const name = raw.trim().split(/\s+as\s+/)[0];
      if (name) assert(name in mod, `${name} missing from ${modPath}`);
    }
  }
});

test("createPose aligns east/up/south metres with map-render Pose", () => {
  const lat = 47.3702;
  const lon = 8.5432;
  const h = 412.0;
  const pose = createPose(lat, lon, h);

  // Moving 50 m east and 20 m south (i.e. +50 east, +20 south) should match relative() within 1 mm.
  const moved = stepGeo(lat, lon, 50, 20, h);
  const [rx, ry, rz] = pose.relative(moved.lat, moved.lon, h + 3.5);
  assert(Math.abs(rx - 50) < 0.02, `east mismatch: ${rx}`);
  assert(Math.abs(rz - 20) < 0.02, `south mismatch: ${rz}`);
  assert(Math.abs(ry - 3.5) < 0.02, `up mismatch: ${ry}`);

  const [de, ds] = deltaGeo(lat, lon, moved.lat, moved.lon, h);
  assert(Math.abs(de - 50) < 1e-3);
  assert(Math.abs(ds - 20) < 1e-3);
  assert(Math.abs(distanceM(lat, lon, moved.lat, moved.lon) - Math.hypot(50, 20)) < 1e-3);
});

test("cameraEuler matches map_render::View forward and right vectors", () => {
  // Verify Ry(-heading) * Rx(pitch) maps Three.js camera forward (0,0,-1) & right (1,0,0)
  // to map-render's forward = (sin(h)*cos(p), sin(p), -cos(h)*cos(p)) and right = (cos(h), 0, sin(h)).
  for (const [headingDeg, pitchDeg] of [[0, 0], [35, -12], [195, -8], [345, 5]]) {
    const e = cameraEuler(headingDeg, pitchDeg);
    assert.equal(e.order, "YXZ");
    const cx = Math.cos(e.x), sx = Math.sin(e.x);
    const cy = Math.cos(e.y), sy = Math.sin(e.y);
    // Apply Rx(e.x) then Ry(e.y) to (0, 0, -1):
    const fx1 = 0, fy1 = sx, fz1 = -cx;
    const fx = fx1 * cy + fz1 * sy;
    const fy = fy1;
    const fz = -fx1 * sy + fz1 * cy;

    const h = (headingDeg * Math.PI) / 180;
    const p = (pitchDeg * Math.PI) / 180;
    const expFx = Math.sin(h) * Math.cos(p);
    const expFy = Math.sin(p);
    const expFz = -Math.cos(h) * Math.cos(p);
    assert(Math.hypot(fx - expFx, fy - expFy, fz - expFz) < 1e-12);

    // Apply Rx(e.x) then Ry(e.y) to (1, 0, 0):
    const rx = cy, ry = 0, rz = -sy;
    assert(Math.hypot(rx - Math.cos(h), ry, rz - Math.sin(h)) < 1e-12);
  }
});

test("headingTo, wrapAngleDeg and ecef produce sensible bearings", () => {
  const north = stepGeo(47.37, 8.54, 0, -100, 410);
  const east = stepGeo(47.37, 8.54, 100, 0, 410);
  assert(headingTo(47.37, 8.54, north.lat, north.lon) < 0.1 || headingTo(47.37, 8.54, north.lat, north.lon) > 359.9);
  assert(Math.abs(headingTo(47.37, 8.54, east.lat, east.lon) - 90) < 0.1);
  assert.equal(wrapAngleDeg(190), -170);
  assert.equal(wrapAngleDeg(-190), 170);
  const p = ecef(0, 0, 0);
  assert(Math.abs(p[0] - 6_378_137) < 1e-6 && Math.abs(p[1]) < 1e-6 && Math.abs(p[2]) < 1e-6);
});

function rider() {
  return {
    lat: 47.37, lon: 8.54, height: 410, heading: 0,
    ve: 0, vs: 0, slopeE: 0, slopeS: 0, paved: true, bailTimer: 0,
  };
}

test("arrows match WASD, the brake wins over pushing, and the board stays stopped", () => {
  const press = (...codes) => controls(new Set(codes));
  for (const [key, arrow] of [["W", "Up"], ["S", "Down"], ["A", "Left"], ["D", "Right"]]) {
    assert.deepEqual(press("Key" + key), press("Arrow" + arrow));
  }
  const p = rider();
  carve(p, press("KeyW", "KeyA"), 0.05);
  assert(p.ve < 0 && p.vs < 0);
  carve(p, press("KeyW", "ArrowDown"), 0.05);
  assert.equal(Math.hypot(p.ve, p.vs), 0);
  p.slopeS = 0.45;
  carve(p, press("ArrowRight"), 0.05);
  assert.equal(Math.hypot(p.ve, p.vs), 0);
  assert(press("KeyQ").manual && !press("KeyS").manual);
  assert.equal(press("KeyA", "KeyD").steer, 0);
});

test("a slide hits the second wall and cannot tunnel even at low frame rates", () => {
  const p = rider();
  const offset = (lat, lon) => deltaGeo(47.37, 8.54, lat, lon, p.height);
  const map = {
    groundAt: () => ({ height: 410 }),
    sweep(lat, lon, lat1, lon1, above, radius) {
      const [x, y] = offset(lat, lon);
      const [tx, ty] = offset(lat1, lon1);
      const e = tx > x ? (1 - radius - x) / (tx - x) : Infinity;
      const s = ty > y ? (2 - radius - y) / (ty - y) : Infinity;
      return { fraction: Math.min(1, e, s), east: e < s ? -1 : 0, south: e < s ? 0 : -1, wall: true };
    },
  };
  for (const above of [0, 0.55, 2]) {
    p.ve = p.vs = 20;
    move(map, p, 0.2, above);
    const [x, y] = offset(p.lat, p.lon);
    assert(x <= 1 - RADIUS && x > 1 - RADIUS - 0.01);
    assert(y <= 2 - RADIUS && y > 2 - RADIUS - 0.01);
    assert.equal(Math.hypot(p.ve, p.vs), 0);
  }
  p.ve = -5;
  move(map, p, 0.1, 0);
  assert(offset(p.lat, p.lon)[0] < 0);
});

test("missing ground or collision data stops travel", () => {
  for (const ready of [false, true]) {
    const p = rider();
    p.vs = -12;
    move({ sweep: () => ready ? { fraction: 1 } : null, groundAt: () => ready ? null : {} }, p, 0.05, 0);
    assert.deepEqual(p, rider());
  }
});
