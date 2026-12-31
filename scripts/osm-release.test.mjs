import { test } from 'node:test'
import assert from 'node:assert/strict'
import { createHash } from 'node:crypto'
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { basename, join } from 'node:path'
import { fetchRegion, publish, restore } from './osm-release.mjs'

const digest = (bytes, algorithm = 'sha256') => createHash(algorithm).update(bytes).digest('hex')
const a = 'https://download.geofabrik.de/a.osm.pbf'
const b = 'https://download.geofabrik.de/b.osm.pbf'

test('verified generations, interrupted uploads and a pinned border job', t => {
  const cwd = process.cwd()
  const tmp = mkdtempSync(join(tmpdir(), 'osm-'))
  t.after(() => {
    process.chdir(cwd)
    rmSync(tmp, { recursive: true, force: true })
  })
  const data = new Map([['unrelated', 'keep']])
  const remote = {
    list: () => new Map([...data].reverse().map(([n, bytes]) => [n, 'sha256:' + digest(bytes)])),
    put(file) {
      assert.ok(!data.has(basename(file)))
      data.set(basename(file), readFileSync(file))
    },
    get(name, dir) {
      mkdirSync(dir, { recursive: true })
      writeFileSync(join(dir, name), data.get(name))
    },
    remove(name) { data.delete(name) }
  }
  const stage = (n, value) => {
    process.chdir(mkdtempSync(join(tmp, 'run-')))
    mkdirSync('inputs')
    writeFileSync('inputs/geofabrik.json', '{"features":[{}]}')
    writeFileSync('inputs/md5.json', JSON.stringify({ [a]: digest(value, 'md5'), [b]: digest('fixed', 'md5') }))
    writeFileSync('inputs/a.osm.pbf', value)
    if (n === 1) writeFileSync('inputs/b.osm.pbf', 'fixed')
  }
  stage(1, 'one')
  publish(remote, 'inputs', '1-1')
  assert.equal(data.size, 5)
  stage(2, 'two')
  writeFileSync('inputs/a.osm.pbf', 'wrong')
  assert.throws(() => publish(remote, 'inputs', '2-1'), /Bad extract/)
  stage(3, 'two')
  const interrupted = { ...remote, put(file) {
    if (basename(file).startsWith('generation-')) throw Error('interrupted')
    remote.put(file)
  } }
  assert.throws(() => publish(interrupted, 'inputs', '3-1'), /interrupted/)
  restore(remote)
  const old = JSON.parse(readFileSync('previous.json'))
  assert.equal(old[a], digest('one', 'md5'))
  // A failed upload must not turn into an unchecked cache hit on retry.
  const changed = 'osm-' + digest('two', 'md5') + '-a.osm.pbf'
  data.set(changed, 'corrupt')
  stage(4, 'two')
  assert.throws(() => publish(remote, 'inputs', '4-1'), /Conflicting extract/)
  data.set(changed, 'two')
  stage(4, 'two')
  publish(remote, 'inputs', '4-1')
  mkdirSync('world')
  writeFileSync('world/plan.json', JSON.stringify({
    extracts: Object.entries(old).map(([url, md5]) => ({ url, md5 })),
    regions: [
      { id: 'border', osm_urls: [a, b] },
      { id: 'inner', osm_urls: [a] }
    ]
  }))
  let downloads = 0
  const counted = { ...remote, get(name, dir) { downloads++; remote.get(name, dir) } }
  fetchRegion(counted, ['border@1/3', 'border@2/3', 'inner'])
  assert.equal(downloads, 2)
  assert.equal(readFileSync('.maps/osm/a.osm.pbf', 'utf8'), 'one')
  assert.equal(readFileSync('.maps/osm/b.osm.pbf', 'utf8'), 'fixed')
  fetchRegion(remote, 'border@2/3')
  assert.equal(readFileSync('.maps/osm/a.osm.pbf', 'utf8'), 'one')
  assert.equal(readFileSync('.maps/osm/b.osm.pbf', 'utf8'), 'fixed')
  stage(5, 'three')
  publish(remote, 'inputs', '5-1')
  assert.ok(!data.has('generation-1-1.json'))
  assert.ok(!data.has('osm-' + old[a] + '-a.osm.pbf'))
  assert.ok(data.has('generation-4-1.json') && data.has('generation-5-1.json'))
  assert.equal(data.get('unrelated'), 'keep')
  assert.equal(data.size, 7)
  stage(6, 'three')
  publish(remote, 'inputs', '6-1')
  assert.ok(!data.has('generation-6-1.json'))
})

test('manual and scheduled checks pin covered sources and preserve dated files elsewhere', async () => {
  const { withMirror, buildPlan } = await import('./maps-plan.mjs')
  const source = 'https://download.geofabrik.de/europe/switzerland/switzerland-latest.osm.pbf'
  const pin = '1'.repeat(32)
  const mirror = { [source]: pin }
  const original = readFileSync('regions/ch/ticino-south.toml', 'utf8')
  const config = withMirror(original, 'ch-ticino-south', mirror, 'many-town/many-town')
  const plan = buildPlan({ regions: ['ch-ticino-south'] }, () => config)
  assert.ok(plan.extracts.includes(`${pin} https://github.com/many-town/many-town/releases/download/osm/osm-${pin}-switzerland-latest.osm.pbf`))
  assert.ok(plan.extracts.some(line => /nord-ovest-\d{6}\.osm\.pbf$/.test(line)))
  assert.equal(withMirror(original, 'ch-ticino-south', {}, 'org/repo'), original)
})
