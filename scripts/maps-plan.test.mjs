import assert from "node:assert/strict";
import { describe, it } from "node:test";
import { buildPlan, plan } from "./maps-plan.mjs";

const parts = (name) => ({ "ch-big": 3, "ch-lugano": 1 })[name] ?? (() => { throw Error(`No ${name}`); })();
const says = (...messages) => plan({ messages }, parts);
/** Compares only the named fields, each in full. */
const has = (actual, wanted) => assert.deepEqual(Object.fromEntries(Object.keys(wanted).map((k) => [k, actual[k]])), wanted);

describe("maps-plan", () => {
  it("publishes what a commit asks for, big regions in parts", () => {
    assert.deepEqual(says("Build the south\n\nMaps: publish ch-big ch-lugano\n\nCo-Authored-By: X <x@y>", "Other"), {
      jobs: ["ch-big@1/3", "ch-big@2/3", "ch-big@3/3", "ch-lugano"], drop: [], publish: true, rollback: "", key: "ch-big+ch-lugano",
    });
    has(says("a\n\nMaps: publish ch-lugano", "b\n\nMaps: publish ch-lugano\nMaps: drop ch-big"), { jobs: ["ch-lugano"], drop: ["ch-big"], publish: true });
  });

  it("plans the Slovenian toll corridor with its dated extract without publishing", () => {
    const result = buildPlan({ regions: ["si-hrusica"] });
    has(result, { jobs: ["si-hrusica"], publish: false });
    assert.equal(result.extracts.length, 1);
    assert.match(result.extracts[0], /^[a-f0-9]{32} https:\/\/download\.geofabrik\.de\/europe\/slovenia\/slovenia-\d{6}\.osm\.pbf$/);
  });

  it("checks every part and every adjacent toll plaza even on a dry run", () => {
    const plazas = ["it-a1-napoli-nord", "it-a21-cremona", "it-a21-manerbio", "si-hrusica", "at-bosruck"];
    const { jobs, highways, publish, plazas: checked } = buildPlan({ regions: ["ch-lugano", "it-transit-nw", ...plazas] });
    assert.equal(publish, false);
    assert.deepEqual(highways, jobs.filter((job) => job !== "ch-lugano"));
    assert.deepEqual(checked, plazas);
    assert.ok(highways.filter((job) => job.startsWith("it-transit-nw@")).length > 1);
    assert.deepEqual(buildPlan({ messages: ["Maps: pack"] }).highways, []);
  });

  it("shares downloads across parts while keeping separate country extracts", () => {
    const { jobs, extracts } = buildPlan({ regions: ["ch-ticino-south", "si-hrusica"] });
    assert.ok(jobs.length > 2);
    assert.ok(jobs.includes("si-hrusica"));
    assert.equal(extracts.length, 3);
  });

  it("collects every extract from a cross-border region with multiple [[osm]] entries", () => {
    const files = {
      "ch-border": `
id = "ch-border"
parts = 2

[[osm]]
url = "https://download.geofabrik.de/europe/switzerland-261226.osm.pbf"
md5 = "27e0484df9fb09fd3ff6ebd254851217"

[[osm]]
url = "https://download.geofabrik.de/europe/italy/nord-ovest-261226.osm.pbf"
md5 = "35fdf8e83aa80095dc4f67c4da026759"
`,
      "it-next": `
id = "it-next"

[osm]
url = "https://download.geofabrik.de/europe/italy/nord-ovest-261226.osm.pbf"
md5 = "35fdf8e83aa80095dc4f67c4da026759"
`,
    };
    const { jobs, extracts } = buildPlan({ regions: ["ch-border", "it-next"] }, (name) => files[name]);
    assert.deepEqual(jobs, ["ch-border@1/2", "ch-border@2/2", "it-next"]);
    assert.deepEqual(extracts, [
      "27e0484df9fb09fd3ff6ebd254851217 https://download.geofabrik.de/europe/switzerland-261226.osm.pbf",
      "35fdf8e83aa80095dc4f67c4da026759 https://download.geofabrik.de/europe/italy/nord-ovest-261226.osm.pbf",
    ]);
    assert.throws(() => buildPlan({ regions: ["ch-empty"] }, () => "id = \"ch-empty\"\nosm = []\n"));
  });

  it("does nothing for ordinary commits", () => {
    for (const text of ["Fix maps", "Say how Maps: publish works", "  Maps: publish ch-lugano", ""]) has(says(text), { jobs: [], publish: false });
  });

  it("packs an existing release without rebuilding a region", () => {
    assert.deepEqual(says("Repackage the current snapshot\n\nMaps: pack"), { jobs: [], drop: [], publish: true, rollback: "", key: "pack" });
    assert.throws(() => says("Maps: pack ch-test"));
  });

  it("rolls back alone", () => {
    assert.deepEqual(says("Maps: rollback 2a80fc209963c844e354"), { jobs: [], drop: [], publish: true, rollback: "2a80fc209963c844e354", key: "rollback-2a80fc209963c844e354" });
    assert.throws(() => says("Maps: rollback 2a80fc209963c844e354\nMaps: publish ch-lugano"));
  });

  it("produces stable concurrency keys for identical region sets and empty key for checks", () => {
    const a = says("Maps: publish ch-lugano ch-big\nMaps: drop ch-big");
    const b = says("Maps: publish ch-big ch-lugano\nMaps: drop ch-big");
    assert.equal(a.key, "ch-big+ch-lugano+drop-ch-big");
    assert.equal(b.key, a.key);
    assert.equal(says("Regular commit").key, "");
  });

  it("refuses what could end up in a shell or doesn't exist", () => {
    for (const line of ["publish ch-lugano;id", "publish $(id)", "publish ../x", "rollback x", "publish ch-nowhere", "erase ch-big"]) assert.throws(() => says(`Maps: ${line}`));
  });
});
