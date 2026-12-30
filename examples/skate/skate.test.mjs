import assert from "node:assert/strict";
import { test } from "node:test";
import { CityCollider } from "./collider.js";

// Minimal Three.js math double so this test runs cleanly in CI without npm install.
function miniThree() {
  class Vector3 {
    constructor(x = 0, y = 0, z = 0) { this.x = x; this.y = y; this.z = z; }
    fromBufferAttribute(attr, i) {
      this.x = attr.array[i * 3];
      this.y = attr.array[i * 3 + 1];
      this.z = attr.array[i * 3 + 2];
      return this;
    }
    applyMatrix4() { return this; }
    subVectors(a, b) { this.x = a.x - b.x; this.y = a.y - b.y; this.z = a.z - b.z; return this; }
    crossVectors(a, b) {
      const ax = a.x, ay = a.y, az = a.z, bx = b.x, by = b.y, bz = b.z;
      this.x = ay * bz - az * by;
      this.y = az * bx - ax * bz;
      this.z = ax * by - ay * bx;
      return this;
    }
    length() { return Math.hypot(this.x, this.y, this.z); }
    divideScalar(s) { this.x /= s; this.y /= s; this.z /= s; return this; }
  }
  class Box3 {
    constructor() {
      this.min = new Vector3(Infinity, Infinity, Infinity);
      this.max = new Vector3(-Infinity, -Infinity, -Infinity);
    }
    expandByPoint(p) {
      this.min.x = Math.min(this.min.x, p.x);
      this.min.y = Math.min(this.min.y, p.y);
      this.min.z = Math.min(this.min.z, p.z);
      this.max.x = Math.max(this.max.x, p.x);
      this.max.y = Math.max(this.max.y, p.y);
      this.max.z = Math.max(this.max.z, p.z);
      return this;
    }
  }
  return { Vector3, Box3 };
}

function mesh(matName, verts) {
  return {
    isMesh: true,
    material: { name: matName, userData: {} },
    matrixWorld: null,
    geometry: {
      getAttribute: (name) => (name === "position" ? { array: verts, count: verts.length / 3 } : null),
      getIndex: () => null,
    },
  };
}

test("CityCollider samples sloped asphalt, detects kerbs, water and rebounds off walls", () => {
  const THREE = miniThree();
  const collider = new CityCollider(THREE, 5);
  const scene = {
    updateWorldMatrix() {},
    traverse(fn) {
      // Sloped asphalt street: y rises from 0 at x=0 to 2 at x=10
      fn(mesh("many-town:asphalt", [
        0, 0, 0,   0, 0, 10,   10, 2, 10,
        0, 0, 0,   10, 2, 10,  10, 2, 0,
      ]));
      // Kerb strip along z = 10
      fn(mesh("many-town:kerb", [
        0, 0.15, 10,  0, 0.15, 10.4,  10, 2.15, 10.4,
      ]));
      // Building wall at x = 0 facing +X (CCW seen from +X)
      fn(mesh("many-town:wall", [
        0, 0, 0,   0, 8, 10,   0, 0, 10,
        0, 0, 0,   0, 8, 0,    0, 8, 10,
      ]));
      // Limmat water at x in [-10, -2]
      fn(mesh("many-town:water", [
        -10, -3, 0,  -10, -3, 10,  -2, -3, 10,
      ]));
    },
  };
  collider.addScene(scene);

  const g = collider.sampleGround(5, 5);
  assert(g, "ground found");
  assert.equal(g.kind, "asphalt");
  assert(Math.abs(g.y - 1.0) < 1e-4, `expected y=1.0, got ${g.y}`);
  assert(g.nx < -0.1, "downhill slope normal points toward -X");

  const edge = collider.findGrindEdge(5, 1.1, 9.5);
  assert(edge, "kerb grind edge detected");
  assert(Math.abs(edge.dirX) > 0.9, "grind runs along kerb");

  const waterY = collider.sampleWater(-6, 5);
  assert.equal(waterY, -3);

  const pos = { x: 0.2, y: 0.5, z: 5 };
  const vel = { x: -8, y: 0, z: 0 };
  assert.equal(collider.resolveWall(pos, vel), true);
  assert(pos.x >= 0.54, `pushed out of wall: ${pos.x}`);
  assert(vel.x > 0, "velocity bounced off wall");
});
