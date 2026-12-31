// Release inputs are immutable. The newest uploaded manifest commits a generation.
import { isDeepStrictEqual } from 'node:util'
import { execFileSync } from 'node:child_process'
import { mkdirSync, readFileSync, renameSync, statSync, writeFileSync } from 'node:fs'
import { basename, join } from 'node:path'
import { pathToFileURL } from 'node:url'

const manifest = /^generation-\d+-\d+\.json$/
const managed = /^(geofabrik-[0-9a-f]{64}\.json|osm-[0-9a-f]{32}-[a-zA-Z0-9_.-]+\.osm\.pbf)$/
const gh = (...args) => execFileSync('gh', args, { encoding: 'utf8', maxBuffer: 8 << 20 }).trim()
const hash = (file, algorithm = 'sha256') => execFileSync(algorithm + 'sum', [file], { encoding: 'utf8' }).split(' ')[0]
const json = file => JSON.parse(readFileSync(file, 'utf8'))
const indexName = gen => `geofabrik-${gen.index}.json`
const extractName = (url, md5) => `osm-${md5}-${basename(url)}`

function files(gen) {
  const names = [indexName(gen)]
  const sources = new Set()
  if (!/^[a-f0-9]{64}$/.test(gen.index)) throw Error('Invalid index digest')
  for (const [url, md5] of Object.entries(gen.extracts)) {
    if (!/^https:\/\/download\.geofabrik\.de\/[a-zA-Z0-9_./-]+\.osm\.pbf$/.test(url) ||
        !/^[0-9a-f]{32}$/.test(md5)) throw Error('Invalid extract or checksum')
    sources.add(basename(url))
    names.push(extractName(url, md5))
  }
  if (!sources.size || sources.size !== names.length - 1)
    throw Error('Missing extracts or conflicting filenames')
  return names
}

function github() {
  const repo = 'repos/' + process.env.GH_REPO
  return {
    list() {
      const id = gh('api', repo + '/releases/tags/osm', '--jq', '.id')
      const lines = gh('api', '--paginate', repo + '/releases/' + id + '/assets?per_page=100',
        '--jq', '.[] | [.id,.name,.digest] | @tsv')
      return new Map(lines.split('\n').filter(Boolean).map(line => line.split('\t'))
        .sort((a, b) => Number(b[0]) - Number(a[0])).map(([, name, digest]) => [name, digest]))
    },
    // Public asset URLs avoid spending API requests on every region job.
    get(name, dir) {
      mkdirSync(dir, { recursive: true })
      execFileSync('curl', ['-fsSL', '--retry', '4', '--retry-all-errors', '--connect-timeout', '15',
        '--max-time', '600', '-o', join(dir, name),
        'https://github.com/' + process.env.GH_REPO + '/releases/download/osm/' + name])
    },
    put(file) { gh('release', 'upload', 'osm', file) },
    remove(name) { gh('release', 'delete-asset', 'osm', name, '--yes') }
  }
}

function download(remote, assets, name, dir) {
  const path = join(dir, name)
  remote.get(name, dir)
  if (assets.get(name) !== 'sha256:' + hash(path)) throw Error('Bad download: ' + name)
  return path
}

function current(remote, assets) {
  const name = [...assets.keys()].find(n => manifest.test(n))
  if (!name) return
  const gen = json(download(remote, assets, name, 'previous'))
  for (const file of files(gen)) if (!assets.has(file)) throw Error('Missing release asset: ' + file)
  return { name, gen }
}

export function publish(remote, dir, version) {
  let assets = remote.list()
  const previous = current(remote, assets)
  const index = join(dir, 'geofabrik.json')
  if (!json(index).features?.length) throw Error('Empty Geofabrik index')
  const gen = { index: hash(index), extracts: json(join(dir, 'md5.json')) }
  const names = files(gen)
  const keep = new Set(names)
  if (previous) {
    if (isDeepStrictEqual(gen, previous.gen)) {
      console.log('OSM release is current')
      return
    }
    keep.add(previous.name)
    for (const name of files(previous.gen)) keep.add(name)
  }
  const pending = new Map()
  mkdirSync('upload', { recursive: true })
  function stage(src, name) {
    if (statSync(src).size >= 2 ** 31) throw Error(name + ' exceeds the GitHub release file limit')
    const file = join('upload', name)
    renameSync(src, file)
    pending.set(file, 'sha256:' + hash(file))
  }
  if (!assets.has(indexName(gen))) stage(index, indexName(gen))
  else if (assets.get(indexName(gen)) !== 'sha256:' + gen.index) throw Error('Conflicting index')
  for (const [url, md5] of Object.entries(gen.extracts)) {
    const name = extractName(url, md5)
    if (previous?.gen.extracts[url] === md5) continue
    const src = join(dir, basename(url))
    if (hash(src, 'md5') !== md5) throw Error('Bad extract: ' + url)
    if (!assets.has(name)) stage(src, name)
    else if (assets.get(name) !== 'sha256:' + hash(src)) throw Error('Conflicting extract: ' + name)
  }
  const head = 'generation-' + version + '.json'
  if (!manifest.test(head) || assets.size + pending.size + 1 > 1000) throw Error('Invalid generation or too many assets')
  for (const file of pending.keys()) remote.put(file)
  assets = remote.list()
  for (const [file, digest] of pending)
    if (assets.get(basename(file)) !== digest) throw Error('Failed to verify ' + file)
  const path = join('upload', head)
  writeFileSync(path, JSON.stringify(gen, null, 2) + '\n')
  remote.put(path)
  if (remote.list().get(head) !== 'sha256:' + hash(path)) throw Error('Failed to verify ' + head)
  // Retire old manifests before their data. Never touch unrelated assets.
  for (const pattern of [manifest, managed])
    for (const name of assets.keys()) if (pattern.test(name) && !keep.has(name)) remote.remove(name)
  console.log('Published ' + head)
}

export function restore(remote) {
  const assets = remote.list()
  const latest = current(remote, assets)
  if (!latest) throw Error('No published OSM inputs')
  const index = download(remote, assets, indexName(latest.gen), 'previous')
  if (hash(index) !== latest.gen.index) throw Error('Mismatched index')
  renameSync(index, 'geofabrik.json')
  writeFileSync('previous.json', JSON.stringify(latest.gen.extracts))
}

export function fetchRegion(remote, regions) {
  const list = Array.isArray(regions) ? regions : [regions]
  const plan = json('world/plan.json')
  const wanted = new Set()
  for (const region of list) {
    const entry = plan.regions.find(r => r.id === region.split('@')[0])
    if (!entry) throw Error('Unknown region: ' + region)
    for (const url of entry.osm_urls) wanted.add(url)
  }
  const sums = new Map(plan.extracts.map(e => [e.url, e.md5]))
  const dir = '.maps/osm'
  mkdirSync(dir, { recursive: true })
  for (const url of wanted) {
    const md5 = sums.get(url)
    const name = extractName(url, md5)
    if (!managed.test(name) || !name.startsWith('osm-')) throw Error('Invalid extract: ' + url)
    remote.get(name, dir)
    const path = join(dir, name)
    if (hash(path, 'md5') !== md5) throw Error('Bad download: ' + name)
    renameSync(path, join(dir, basename(url)))
  }
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  const remote = github()
  switch (process.argv[2]) {
    case 'publish': publish(remote, 'inputs', process.env.GITHUB_RUN_ID + '-' + process.env.GITHUB_RUN_ATTEMPT); break
    case 'restore': restore(remote); break
    case 'fetch': fetchRegion(remote, process.env.REGIONS ? JSON.parse(process.env.REGIONS) : process.env.REGION); break
    default: throw Error('Expected publish, restore or fetch')
  }
}
