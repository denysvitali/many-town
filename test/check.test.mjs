import assert from 'node:assert/strict'
import { mkdir, mkdtemp, readFile, rm, symlink, writeFile } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { test } from 'node:test'
import { check } from '../src/check.mjs'
import { EVIDENCE, KINDS, MATERIALS, PROPERTIES } from '../src/rules.mjs'
import { degrees, ecef, plane } from '../src/geo.mjs'

const AT = [47.37, 8.54]

/** A box in metres: width east, depth north, height. */
function box(w, d, h, { material = 'brick.red', node = {}, extra = {}, y = 0 } = {}) {
  const p = []
  for (const x of [-w / 2, w / 2]) for (const v of [y, y + h]) for (const z of [-d / 2, d / 2]) p.push(x, v, z)
  const q = [[0, 1, 3, 2], [4, 6, 7, 5], [0, 4, 5, 1], [2, 3, 7, 6], [0, 2, 6, 4], [1, 5, 7, 3]].flatMap(([a, b, c, e]) => [a, b, c, a, c, e])
  const bin = Buffer.concat([Buffer.from(new Float32Array(p).buffer), Buffer.from(new Uint16Array(q).buffer)])
  const json = {
    asset: { version: '2.0' }, scene: 0, scenes: [{ nodes: [0] }], nodes: [{ mesh: 0, ...node }],
    meshes: [{ primitives: [{ attributes: { POSITION: 0 }, indices: 1, material: 0 }] }], materials: [{ name: material }],
    buffers: [{ byteLength: bin.length }], bufferViews: [{ buffer: 0, byteLength: 96 }, { buffer: 0, byteOffset: 96, byteLength: 72 }],
    accessors: [{ bufferView: 0, componentType: 5126, count: 8, type: 'VEC3' }, { bufferView: 1, componentType: 5123, count: 36, type: 'SCALAR' }], ...extra,
  }
  return glb(json, bin)
}
function glb(json, bin) {
  let text = Buffer.from(JSON.stringify(json))
  text = Buffer.concat([text, Buffer.alloc((4 - text.length % 4) % 4, 32)])
  const head = (n, k) => { const b = Buffer.alloc(8); b.writeUInt32LE(n, 0); b.writeUInt32LE(k, 4); return b }
  const body = Buffer.concat([head(text.length, 0x4e4f534a), text, head(bin.length, 0x004e4942), bin])
  const top = Buffer.alloc(12); top.write('glTF'); top.writeUInt32LE(2, 4); top.writeUInt32LE(12 + body.length, 8)
  return Buffer.concat([top, body])
}
const ring = (w, d) => [[-w, -d], [w, -d], [w, d], [-w, d]].map(([x, y]) => degrees(...AT, x / 2, y / 2))
const manifest = () => ({
  format: 1, project: { name: 'Test', credit: 'Ada' }, confirmed: { by: 'Ada', date: '2026-12-29', own_work: true, licence: 'CC-BY-4.0' },
  sources: [{ id: 'me', name: 'Own model', own: true, licence: 'CC-BY-4.0' }, { id: 'osm', name: 'OpenStreetMap', url: 'https://osm.org', licence: 'ODbL-1.0' }],
})
const hall = () => ({
  id: 'hall', kind: 'building', at: AT, outline: ring(40, 10), same: ['osm:way/1'],
  claims: [{ property: 'height', value: 12, evidence: 'mapped', source: 'osm', observed: '2026' }],
  model: { file: 'models/hall.glb', at: AT, heading: 0, base: 'ground', licence: 'CC-BY-4.0', evidence: 'observed', source: 'me', observed: '2026' },
})

/** Checks a package after `change` has spoilt it. */
async function run(change = () => {}, after = () => {}) {
  const folder = await mkdtemp(join(tmpdir(), 'many-town-'))
  const p = { manifest: manifest(), features: [hall()], models: { 'hall.glb': box(40, 10, 12) } }
  change(p)
  await mkdir(join(folder, 'models'))
  await writeFile(join(folder, 'manifest.json'), JSON.stringify(p.manifest))
  await writeFile(join(folder, 'features.jsonl'), p.features.map(f => typeof f === 'string' ? f : JSON.stringify(f)).join('\n'))
  for (const [name, bytes] of Object.entries(p.models)) await writeFile(join(folder, 'models', name), bytes)
  await after(folder)
  try { return await check(folder) } finally { await rm(folder, { recursive: true }) }
}
const refuses = (name, pattern, change, after) => test(`refuses ${name}`, async () => {
  const { errors } = await run(change, after)
  assert.ok(errors.some(e => pattern.test(e)), `expected ${pattern}, got ${JSON.stringify(errors)}`)
})

test('a good package passes', async () => {
  const { errors, warnings, summary } = await run()
  assert.deepEqual([errors, warnings], [[], []])
  assert.deepEqual([summary.models, summary.triangles, summary.claims], [1, 12, 1])
})
test('a heading turns the model clockwise', async () => {
  const turned = async heading => (await run(p => {
    p.features[0].outline = [[-15, -10], [15, 10]].flatMap(([x, y], i) => i ? [[x + 3, y - 4], [x - 3, y + 4]] : [[x - 3, y + 4], [x + 3, y - 4]]).map(([x, y]) => degrees(...AT, x, y))
    p.features[0].model.heading = heading
  })).errors.length
  // The long side points to 56 degrees from north, so 90 - 56 = 34 anticlockwise.
  assert.equal(await turned(-34), 0)
  assert.ok(await turned(34))
})
test('node transforms count', async () => {
  const { errors } = await run(p => { p.models['hall.glb'] = box(4000, 1000, 1200, { node: { scale: [0.01, 0.01, 0.01] } }) })
  assert.deepEqual(errors, [])
})
test('degrees and metres agree', () => {
  for (const at of [AT, [-33.9, 151.2], [69.6, -18.9]]) {
    const back = plane(...at)(...degrees(...at, 1234, -987))
    assert.ok(Math.hypot(back[0] - 1234, back[1] + 987) < 1e-4)
  }
  // A quarter of the equator.
  assert.ok(Math.abs(ecef(0, 90)[1] - 6378137) < 1e-6)
})
test('the example in the prompt is valid', async () => {
  const [m, f] = [...(await readFile(new URL('../PROMPT.md', import.meta.url), 'utf8')).matchAll(/```json\n([\s\S]*?)```/g)].map(x => JSON.parse(x[1]))
  const { errors } = await run(p => { p.manifest = m; p.features = [f]; p.models = { 'town-hall.glb': box(15.1, 22.2, 21.5) } })
  assert.deepEqual(errors, [])
})
test('the prompt names every material and property', async () => {
  const prompt = await readFile(new URL('../PROMPT.md', import.meta.url), 'utf8')
  for (const word of [...Object.keys(MATERIALS), ...Object.keys(PROPERTIES), ...KINDS, ...EVIDENCE]) assert.ok(prompt.includes(`\`${word}\``), word)
})

refuses('a missing consent', /Ask them/, p => { delete p.manifest.confirmed })
refuses('Google', /may not be used/, p => { p.manifest.sources[0].name = 'Google Street View' })
refuses('a non-commercial source', /can't be merged/, p => { p.manifest.sources[0].licence = 'CC-BY-NC-4.0' })
refuses('a share-alike model', /can't be used/, p => { p.features[0].model.licence = 'CC-BY-SA-4.0' })
refuses('centimetres', /4000.0 × 1000.0/, p => { p.models['hall.glb'] = box(4000, 1000, 1200) })
refuses('swapped axes', /covers 25%/, p => { p.models['hall.glb'] = box(10, 40, 12) })
refuses('a shifted model', /30.0 m east/, p => { p.features[0].model.at = degrees(...AT, 30, 0) })
refuses('swapped latitude and longitude', /swapped/, p => { p.features[0].outline = ring(40, 10).map(([a, b]) => [b, a]) })
refuses('a frame that was not converted', /Atlantic/, p => { p.features[0].at = [0, 0] })
refuses('a height that contradicts the model', /12.0 m tall/, p => { p.features[0].claims[0].value = 30 })
refuses('a floating model', /from the ground/, p => { p.models['hall.glb'] = box(40, 10, 12, { y: 408 }) })
refuses('unknown materials', /not shared ones/, p => { p.models['hall.glb'] = box(40, 10, 12, { material: 'Material.001' }) })
refuses('own measurements without a method', /needs a "method"/, p => { p.features[0].model.evidence = 'measured' })
refuses('inherited names as properties', /unknown/, p => { p.features[0].claims[0].property = 'constructor' })
refuses('links in a model', /outside/, p => { p.models['hall.glb'] = box(40, 10, 12, { extra: { images: [{ uri: 'http://10.0.0.1/' }] } }) })
refuses('compressed geometry', /KHR_draco/, p => { p.models['hall.glb'] = box(40, 10, 12, { extra: { extensionsRequired: ['KHR_draco_mesh_compression'] } }) })
refuses('a cut file', /length in the header/, p => { p.models['hall.glb'] = p.models['hall.glb'].subarray(0, 200) })
refuses('geometry beyond the file', /outside of the file/, p => { p.models['hall.glb'] = box(40, 10, 12, { extra: { bufferViews: [{ buffer: 0, byteOffset: 9e6 }, { buffer: 0 }] } }) })
refuses('a loop of nodes', /node tree/, p => { p.models['hall.glb'] = box(40, 10, 12, { node: { children: [0] } }) })
refuses('paths out of the package', /must be models/, p => { p.features[0].model.file = '../../etc/passwd' })
refuses('links in the folder', /only manifest.json/, () => {}, folder => symlink('/etc/passwd', join(folder, 'models', 'x.glb')))
refuses('scripts', /only manifest.json/, () => {}, folder => writeFile(join(folder, 'build.js'), ''))
refuses('broken lines', /not a JSON object/, p => { p.features.push('{') })
refuses('the same id twice', /used twice/, p => { p.features.push(hall()) })
