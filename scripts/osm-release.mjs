// Release inputs are immutable. The newest uploaded manifest commits a generation.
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
  if (!/^[a-f0-9]{64}$/.test(gen.index)) throw Error('Invalid index digest')
  for (const [url, md5] of Object.entries(gen.extracts)) {
    if (!/^https:\/\/download\.geofabrik\.de\/[a-zA-Z0-9_./-]+\.osm\.pbf$/.test(url) ||
        !/^[0-9a-f]{32}$/.test(md5)) throw Error('Invalid extract or checksum')
    names.push(extractName(url, md5))
  }
  if (names.length < 2 || new Set(names.map(name => name.replace(/^osm-[0-9a-f]+-/, ''))).size !== names.length)
    throw Error('Missing extracts or conflicting filenames')
  return names
}

function github() {
  const repo = 'repos/' + process.env.GH_REPO
  const id = gh('api', repo + '/releases/tags/osm', '--jq', '.id')
  return {
    list() {
      const lines = gh('api', '--paginate', repo + '/releases/' + id + '/assets?per_page=100',
        '--jq', '.[] | [.id,.name,.digest] | @tsv')
      return new Map(lines.split('\n').filter(Boolean).map(line => line.split('\t'))
        .sort((a, b) => Number(b[0]) - Number(a[0])).map(([, name, digest]) => [name, digest]))
    },
    get(name, dir) { gh('release', 'download', 'osm', '-p', name, '-D', dir) },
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
  const pending = new Map()
  mkdirSync('upload', { recursive: true })
  function stage(src, name) {
    if (statSync(src).size >= 2 ** 31) throw Error(name + ' exceeds the GitHub release file limit')
    const file = join('upload', name)
    renameSync(src, file)
    pending.set(file, 'sha256:' + hash(file))
  }
  if (!assets.has(indexName(gen))) stage(index, indexName(gen))
  for (const [url, md5] of Object.entries(gen.extracts)) {
    const name = extractName(url, md5)
    if (assets.has(name)) continue
    const src = join(dir, basename(url))
    if (hash(src, 'md5') !== md5) throw Error('Bad extract: ' + url)
    stage(src, name)
  }
  const keep = new Set(names)
  if (previous) {
    keep.add(previous.name)
    for (const name of files(previous.gen)) keep.add(name)
  }
  if (previous && indexName(gen) === indexName(previous.gen) &&
      JSON.stringify(Object.entries(gen.extracts).sort()) === JSON.stringify(Object.entries(previous.gen.extracts).sort())) {
    console.log('OSM release is current')
    return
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
  renameSync(index, 'geofabrik.json')
  writeFileSync('previous.json', JSON.stringify(latest.gen.extracts))
}

export function fetchRegion(remote, region) {
  const plan = json('world/plan.json')
  const wanted = plan.regions.find(r => r.id === region.split('@')[0]).osm_urls
  const sums = new Map(plan.extracts.map(e => [e.url, e.md5]))
  const dir = '.maps/osm'
  mkdirSync(dir, { recursive: true })
  for (const url of wanted) {
    const md5 = sums.get(url)
    const name = extractName(url, md5)
    if (!managed.test(name)) throw Error('Invalid extract: ' + url)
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
    case 'fetch': fetchRegion(remote, process.env.REGION); break
    default: throw Error('Expected publish, restore or fetch')
  }
}
