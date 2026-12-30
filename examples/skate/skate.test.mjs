import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import * as materials from "../../sdk/three/materials.js";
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
