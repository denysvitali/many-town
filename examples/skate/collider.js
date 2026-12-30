// Fast 2D spatial-grid triangle collider for many.town glTF exports (100k+ tris).
// Zero DOM dependencies so it can be unit-tested in Node alongside Three.js.
import { parseMaterialTag } from "../../sdk/three/materials.js";

export const GROUND_MATS = new Set([
  "asphalt", "paving", "kerb", "land", "grass", "gravel", "sand", "pitch", "ballast",
  "paint-white", "paint-yellow", "paint-red", "farmland", "woodland", "rock",
]);
export const WALL_MATS = new Set(["wall", "facade", "concrete", "roof-flat", "roof-tiles", "metal", "rail"]);

export class CityCollider {
  constructor(THREE, cellSize = 5) {
    this.THREE = THREE;
    this.cellSize = cellSize;
    this.groundCells = new Map();
    this.wallCells = new Map();
    this.kerbCells = new Map();
    this.waterCells = new Map();
    this.bounds = new THREE.Box3();
    this.roadSpots = [];
  }

  #key(ix, iz) {
    return `${ix},${iz}`;
  }

  #insert(map, tri) {
    const cs = this.cellSize;
    const minX = Math.floor(Math.min(tri.ax, tri.bx, tri.cx) / cs);
    const maxX = Math.floor(Math.max(tri.ax, tri.bx, tri.cx) / cs);
    const minZ = Math.floor(Math.min(tri.az, tri.bz, tri.cz) / cs);
    const maxZ = Math.floor(Math.max(tri.az, tri.bz, tri.cz) / cs);
    for (let ix = minX; ix <= maxX; ix++) {
      for (let iz = minZ; iz <= maxZ; iz++) {
        const k = this.#key(ix, iz);
        let list = map.get(k);
        if (!list) {
          list = [];
          map.set(k, list);
        }
        list.push(tri);
      }
    }
  }

  addScene(root) {
    const { Vector3 } = this.THREE;
    root.updateWorldMatrix(true, true);
    const v0 = new Vector3();
    const v1 = new Vector3();
    const v2 = new Vector3();
    const e1 = new Vector3();
    const e2 = new Vector3();
    const n = new Vector3();

    root.traverse((obj) => {
      if (!obj.isMesh || !obj.geometry) return;
      const matObj = Array.isArray(obj.material) ? obj.material[0] : obj.material;
      const tag = parseMaterialTag(matObj);
      const kind = tag?.material ?? "land";
      const pos = obj.geometry.getAttribute("position");
      if (!pos) return;
      const idx = obj.geometry.getIndex();
      const count = idx ? idx.count : pos.count;
      const mw = obj.matrixWorld;

      for (let i = 0; i < count; i += 3) {
        const a = idx ? idx.getX(i) : i;
        const b = idx ? idx.getX(i + 1) : i + 1;
        const c = idx ? idx.getX(i + 2) : i + 2;
        v0.fromBufferAttribute(pos, a).applyMatrix4(mw);
        v1.fromBufferAttribute(pos, b).applyMatrix4(mw);
        v2.fromBufferAttribute(pos, c).applyMatrix4(mw);
        this.bounds.expandByPoint(v0).expandByPoint(v1).expandByPoint(v2);

        e1.subVectors(v1, v0);
        e2.subVectors(v2, v0);
        n.crossVectors(e1, e2);
        const area2 = n.length();
        if (area2 < 1e-4) continue;
        n.divideScalar(area2);

        const tri = {
          ax: v0.x, ay: v0.y, az: v0.z,
          bx: v1.x, by: v1.y, bz: v1.z,
          cx: v2.x, cy: v2.y, cz: v2.z,
          nx: n.x, ny: n.y, nz: n.z,
          minY: Math.min(v0.y, v1.y, v2.y),
          maxY: Math.max(v0.y, v1.y, v2.y),
          kind,
        };

        if (kind === "water") {
          this.#insert(this.waterCells, tri);
        } else if (GROUND_MATS.has(kind) && n.y > 0.35) {
          this.#insert(this.groundCells, tri);
          if (kind === "kerb") this.#insert(this.kerbCells, tri);
          if ((kind === "asphalt" || kind === "paving") && area2 > 1.5 && n.y > 0.85) {
            this.roadSpots.push({
              x: (v0.x + v1.x + v2.x) / 3,
              y: (v0.y + v1.y + v2.y) / 3,
              z: (v0.z + v1.z + v2.z) / 3,
              kind,
            });
          }
        } else if (WALL_MATS.has(kind) && Math.abs(n.y) < 0.45) {
          this.#insert(this.wallCells, tri);
        } else if (n.y > 0.65 && (kind === "roof-flat" || kind === "concrete")) {
          this.#insert(this.groundCells, tri);
        }
      }
    });
  }

  static #sampleTri(t, x, z) {
    const v0x = t.cx - t.ax, v0z = t.cz - t.az;
    const v1x = t.bx - t.ax, v1z = t.bz - t.az;
    const v2x = x - t.ax, v2z = z - t.az;
    const d00 = v0x * v0x + v0z * v0z;
    const d01 = v0x * v1x + v0z * v1z;
    const d02 = v0x * v2x + v0z * v2z;
    const d11 = v1x * v1x + v1z * v1z;
    const d12 = v1x * v2x + v1z * v2z;
    const denom = d00 * d11 - d01 * d01;
    if (Math.abs(denom) < 1e-10) return null;
    const inv = 1 / denom;
    const u = (d11 * d02 - d01 * d12) * inv;
    const v = (d00 * d12 - d01 * d02) * inv;
    if (u < -0.002 || v < -0.002 || u + v > 1.002) return null;
    return t.ay + u * (t.cy - t.ay) + v * (t.by - t.ay);
  }

  sampleGround(x, z, maxY = Infinity) {
    const cs = this.cellSize;
    const list = this.groundCells.get(this.#key(Math.floor(x / cs), Math.floor(z / cs)));
    if (!list) return null;
    let best = null;
    for (let i = 0; i < list.length; i++) {
      const t = list[i];
      if (t.minY > maxY) continue;
      const y = CityCollider.#sampleTri(t, x, z);
      if (y === null || y > maxY) continue;
      if (!best || y > best.y) {
        best = { y, nx: t.nx, ny: t.ny, nz: t.nz, kind: t.kind };
      }
    }
    return best;
  }

  sampleWater(x, z) {
    const cs = this.cellSize;
    const list = this.waterCells.get(this.#key(Math.floor(x / cs), Math.floor(z / cs)));
    if (!list) return null;
    for (let i = 0; i < list.length; i++) {
      const y = CityCollider.#sampleTri(list[i], x, z);
      if (y !== null) return y;
    }
    return null;
  }

  findGrindEdge(x, y, z, radius = 1.65) {
    const cs = this.cellSize;
    const cx = Math.floor(x / cs), cz = Math.floor(z / cs);
    let best = null;
    let bestD2 = radius * radius;
    for (let dx = -1; dx <= 1; dx++) {
      for (let dz = -1; dz <= 1; dz++) {
        const list = this.kerbCells.get(this.#key(cx + dx, cz + dz));
        if (!list) continue;
        for (let i = 0; i < list.length; i++) {
          const t = list[i];
          if (y < t.minY - 1.3 || y > t.maxY + 1.3) continue;
          const edges = [
            [t.ax, t.ay, t.az, t.bx, t.by, t.bz],
            [t.bx, t.by, t.bz, t.cx, t.cy, t.cz],
            [t.cx, t.cy, t.cz, t.ax, t.ay, t.az],
          ];
          edges.sort((p, q) => ((q[3] - q[0]) ** 2 + (q[5] - q[2]) ** 2) - ((p[3] - p[0]) ** 2 + (p[5] - p[2]) ** 2));
          const [ax, ay, az, bx, by, bz] = edges[0];
          const ex = bx - ax, ez = bz - az;
          const len2 = ex * ex + ez * ez;
          if (len2 < 1e-4) continue;
          const u = Math.max(0, Math.min(1, ((x - ax) * ex + (z - az) * ez) / len2));
          const px = ax + ex * u;
          const py = ay + (by - ay) * u;
          const pz = az + ez * u;
          if (Math.abs(py - y) > 1.3) continue;
          const d2 = (px - x) ** 2 + (pz - z) ** 2;
          if (d2 < bestD2) {
            bestD2 = d2;
            const len = Math.sqrt(len2);
            best = { x: px, y: py + 0.08, z: pz, dirX: ex / len, dirZ: ez / len };
          }
        }
      }
    }
    return best;
  }

  resolveWall(pos, vel, radius = 0.55) {
    const cs = this.cellSize;
    const cx = Math.floor(pos.x / cs), cz = Math.floor(pos.z / cs);
    let hit = false;
    for (let dx = -1; dx <= 1; dx++) {
      for (let dz = -1; dz <= 1; dz++) {
        const list = this.wallCells.get(this.#key(cx + dx, cz + dz));
        if (!list) continue;
        for (let i = 0; i < list.length; i++) {
          const t = list[i];
          if (pos.y + 1.5 < t.minY || pos.y + 0.35 > t.maxY) continue;
          const dist = (pos.x - t.ax) * t.nx + (pos.y + 0.7 - t.ay) * t.ny + (pos.z - t.az) * t.nz;
          if (dist < -0.25 || dist > radius) continue;
          const minX = Math.min(t.ax, t.bx, t.cx) - radius;
          const maxX = Math.max(t.ax, t.bx, t.cx) + radius;
          const minZ = Math.min(t.az, t.bz, t.cz) - radius;
          const maxZ = Math.max(t.az, t.bz, t.cz) + radius;
          if (pos.x < minX || pos.x > maxX || pos.z < minZ || pos.z > maxZ) continue;
          const push = radius - dist;
          pos.x += t.nx * push;
          pos.z += t.nz * push;
          const vn = vel.x * t.nx + vel.z * t.nz;
          if (vn < 0) {
            vel.x -= t.nx * vn * 1.25;
            vel.z -= t.nz * vn * 1.25;
            hit = true;
          }
        }
      }
    }
    return hit;
  }
}
