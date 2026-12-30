import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import {
  MATERIALS,
  FINISHES,
  LIGHTS,
  parseMaterialTag,
  createMaterial,
  applyManyTownMaterials,
  createManyTownLighting,
  formatCredits,
} from "./materials.js";

// Minimal Three.js double so this test runs anywhere without npm install.
function fakeThree() {
  class Color {
    constructor(r = 1, g = 1, b = 1) {
      this.r = r;
      this.g = g;
      this.b = b;
    }
    setRGB(r, g, b) {
      this.r = r;
      this.g = g;
      this.b = b;
      return this;
    }
  }
  class MeshStandardMaterial {
    constructor(params) {
      Object.assign(this, params);
      this.kind = "standard";
    }
  }
  class MeshPhysicalMaterial extends MeshStandardMaterial {
    constructor(params) {
      super(params);
      this.kind = "physical";
    }
  }
  class Group {
    constructor() {
      this.children = [];
    }
    add(c) {
      this.children.push(c);
    }
  }
  class DirectionalLight {
    constructor(color, intensity) {
      this.color = color;
      this.intensity = intensity;
      this.position = { set: (x, y, z) => (this.pos = [x, y, z]) };
      this.shadow = { camera: {}, mapSize: { set: (w, h) => (this.mapSize = [w, h]) } };
    }
  }
  class HemisphereLight {
    constructor(sky, ground, intensity) {
      this.sky = sky;
      this.ground = ground;
      this.intensity = intensity;
    }
  }
  return {
    Color,
    MeshStandardMaterial,
    MeshPhysicalMaterial,
    Group,
    DirectionalLight,
    HemisphereLight,
    FrontSide: 0,
    DoubleSide: 2,
  };
}

test("covers every Material and Finish enum in map.proto", () => {
  const proto = readFileSync(new URL("../../proto/fsdviz/map/v1/map.proto", import.meta.url), "utf8");
  const enumValues = (name) => {
    const m = proto.match(new RegExp(`enum ${name} \\{([\\s\\S]*?)\\n\\}`));
    assert(m, `missing enum ${name}`);
    return [...m[1].matchAll(/^\s*([A-Z0-9_]+)\s*=\s*\d+;/gm)]
      .map((x) => x[1])
      .filter((v) => !v.endsWith("_UNSPECIFIED"));
  };
  const slug = (v, prefix) => {
    const s = v.replace(new RegExp(`^${prefix}`), "").toLowerCase().replaceAll("_", "-");
    return s === "roof-tile" ? "roof-tiles" : s;
  };
  for (const v of enumValues("Material")) {
    const key = slug(v, "");
    assert(MATERIALS[key], `MATERIALS missing ${key} (from Material::${v})`);
  }
  for (const v of enumValues("Finish")) {
    const key = slug(v, "FINISH_");
    assert(FINISHES[key], `FINISHES missing ${key} (from Finish::${v})`);
  }
});

test("upgrades a glTF scene graph and preserves non-many-town materials", () => {
  const THREE = fakeThree();
  const makeMesh = (matName, hasColor = true) => ({
    isMesh: true,
    material: { name: matName, userData: {} },
    geometry: { getAttribute: (n) => (n === "color" && hasColor ? {} : null) },
  });
  const meshes = [
    makeMesh("many-town:asphalt"),
    makeMesh("many-town:wall.luminaire"),
    makeMesh("many-town:water"),
    makeMesh("custom-car-paint"),
  ];
  const root = { traverse: (fn) => meshes.forEach(fn) };

  const res = applyManyTownMaterials(THREE, root, { timeOfDay: "night" });
  assert.equal(res.replaced, 3);
  assert.equal(meshes[0].castShadow, false);
  assert.equal(meshes[0].receiveShadow, true);
  assert.equal(meshes[1].material.emissiveIntensity, 2.2);
  assert.equal(meshes[1].castShadow, true);
  assert.equal(meshes[2].material.kind, "physical");
  assert.equal(meshes[3].material.name, "custom-car-paint");
});

test("lighting presets and credit formatting work cleanly", () => {
  const THREE = fakeThree();
  for (const timeOfDay of Object.keys(LIGHTS)) {
    const rig = createManyTownLighting(THREE, { timeOfDay });
    assert.equal(rig.group.children.length, 2);
    assert(rig.sight > 1000);
  }
  assert.deepEqual(parseMaterialTag("many-town:wall.ashlar"), { material: "wall", finish: "ashlar" });
  assert.equal(createMaterial(THREE, "metal", "tread").metalness, 0.8);
  assert.equal(
    formatCredits({
      sources: [
        { id: "osm", credit: "OpenStreetMap contributors", license: "ODbL-1.0" },
        { id: "swisstopo", credit: "swisstopo", license: "CC-BY-4.0" },
      ],
    }),
    "Map: OpenStreetMap contributors (ODbL-1.0) · swisstopo (CC-BY-4.0) via many.town",
  );
});
