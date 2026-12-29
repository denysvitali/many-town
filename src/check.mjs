// Checks a package. The service runs the same code, so it treats every file
// as hostile: it executes nothing, follows no links and asks no network.
import { createReadStream } from 'node:fs'
import { lstat, readFile, readdir } from 'node:fs/promises'
import { join, relative, sep } from 'node:path'
import { createInterface } from 'node:readline'
import { area, inside, plane } from './geo.mjs'
import { Bad, read } from './glb.mjs'
import { CLOSED, EVIDENCE, FORMAT, KINDS, LICENCES, LIMITS, MATERIALS, OTHER, PROPERTIES } from './rules.mjs'

const isText = v => typeof v === 'string' && v.trim() !== ''
const isObject = v => v !== null && typeof v === 'object' && !Array.isArray(v)
const isDate = v => typeof v === 'string' && /^\d{4}(-\d\d(-\d\d)?)?$/.test(v)
const isPlace = v => Array.isArray(v) && v.length >= 2 && v.every(Number.isFinite) && Math.abs(v[0]) <= 90 && Math.abs(v[1]) <= 180
const FILES = /^(manifest\.json|features\.jsonl|models\/[\w.-]+\.glb)$/

async function list(folder, at = folder, out = []) {
  for (const entry of await readdir(at, { withFileTypes: true })) {
    const path = join(at, entry.name)
    if (entry.isDirectory()) await list(folder, path, out)
    else out.push({ name: relative(folder, path).split(sep).join('/'), path, plain: entry.isFile(), size: (await lstat(path)).size })
  }
  return out
}

export async function check(folder) {
  const errors = [], warnings = []
  const summary = { features: 0, models: 0, triangles: 0, claims: 0, evidence: {}, sources: 0 }
  const done = () => ({ errors, warnings, summary })
  let files
  try { files = await list(folder) } catch { errors.push(`${folder}: no such folder`); return done() }
  for (const f of files) if (!f.plain || !FILES.test(f.name)) errors.push(`${f.name}: only manifest.json, features.jsonl and models/*.glb belong in a package`)
  if (files.reduce((sum, f) => sum + f.size, 0) > LIMITS.total) errors.push('the package is over 500 MB. Split it by district')
  const file = name => files.find(f => f.name === name && f.plain)

  let manifest
  try { manifest = JSON.parse(await readFile(file('manifest.json').path, 'utf8')) } catch { errors.push('manifest.json: missing or not JSON'); return done() }
  if (!isObject(manifest)) { errors.push('manifest.json: not an object'); return done() }
  const say = (ok, text) => ok || errors.push(`manifest.json: ${text}`)
  say(manifest.format === FORMAT, `"format" must be ${FORMAT}`)
  say(isText(manifest.project?.name), '"project.name" is missing')
  say(isText(manifest.project?.credit), '"project.credit" is missing. Ask the author under which name they want to be credited')
  const yes = manifest.confirmed
  say(isText(yes?.by) && isDate(yes?.date) && yes?.own_work === true && LICENCES.model.includes(yes?.licence),
    `"confirmed" needs {"by", "date", "own_work": true, "licence": ${LICENCES.model.map(l => `"${l}"`).join(' or ')}}. Only the author can say this. Ask them, never fill it in yourself`)

  const sources = new Map(), used = new Set()
  if (!Array.isArray(manifest.sources) || !manifest.sources.length) errors.push('manifest.json: "sources" is empty. List where every fact and model comes from, also the author\'s own work')
  for (const [i, s] of (Array.isArray(manifest.sources) ? manifest.sources : []).entries()) {
    const where = `manifest.json: source ${isText(s?.id) ? `"${s.id}"` : i}`
    if (!isObject(s) || !isText(s.id) || !isText(s.name)) { errors.push(`${where}: needs "id" and "name"`); continue }
    if (sources.has(s.id)) errors.push(`${where}: listed twice`)
    sources.set(s.id, s)
    const closed = CLOSED.find(([test]) => test.test(`${s.name} ${s.url ?? ''}`))
    if (closed) errors.push(`${where}: ${closed[1]}. Leave out what came from it`)
    const other = OTHER.test(s.licence ?? '')
    if (!LICENCES.claim.includes(s.licence) && !other) errors.push(`${where}: licence "${s.licence}" can't be merged. Known: ${LICENCES.claim.join(', ')}, or "LicenseRef-..." with "licence_url" for open terms of a public office`)
    if (other && !isText(s.licence_url)) errors.push(`${where}: "licence_url" is missing`)
    if (other) warnings.push(`${where}: a person will read its terms`)
    if (!isText(s.url) && !s.own) errors.push(`${where}: "url" is missing. For the author's own work set "own": true`)
  }

  const ids = new Set(), shown = new Set()
  if (!file('features.jsonl')) { errors.push('features.jsonl: missing'); return done() }
  const lines = createInterface({ input: createReadStream(file('features.jsonl').path), crlfDelay: Infinity })
  let row = 0
  for await (const line of lines) {
    row++
    if (!line.trim()) continue
    if (errors.length > 200) { errors.push('stopped after 200 errors'); break }
    if (++summary.features > LIMITS.features) { errors.push('more than 200,000 features. Split the package by district'); break }
    let f
    try { f = line.length <= LIMITS.line && JSON.parse(line) } catch { f = null }
    if (!isObject(f)) { errors.push(`features.jsonl:${row}: not a JSON object`); continue }
    const where = `features.jsonl:${row}${isText(f.id) ? ` "${f.id}"` : ''}`
    const bad = text => errors.push(`${where}: ${text}`)
    if (!isText(f.id)) bad('"id" is missing. Any text that stays the same in later uploads')
    else if (ids.has(f.id)) bad('this id is used twice')
    ids.add(f.id)
    if (!KINDS.includes(f.kind)) bad(`"kind" must be one of ${KINDS.join(', ')}`)
    if (!isPlace(f.at) || f.at.length !== 2) { bad('"at" must be [latitude, longitude] in degrees'); continue }
    if (f.at[0] === 0 && f.at[1] === 0) bad('lies at 0, 0 in the Atlantic. The project\'s own frame was not converted')
    const to = plane(f.at[0], f.at[1])
    let ring
    if (f.outline !== undefined) {
      if (!Array.isArray(f.outline) || f.outline.length < 3 || !f.outline.every(p => isPlace(p) && p.length === 2)) bad('"outline" needs three or more [latitude, longitude]')
      else {
        ring = f.outline.map(p => to(p[0], p[1]))
        const far = Math.max(...ring.map(p => Math.hypot(...p)))
        if (far > 3000) { bad(`its outline reaches ${Math.round(far)} m from "at". Are latitude and longitude swapped?`); ring = undefined }
        else if (Math.abs(area(ring)) < 0.5) { bad('its outline has no area'); ring = undefined }
      }
    } else if (f.kind === 'building') bad('a building needs its "outline", from the project\'s map data')
    if (f.same !== undefined && !(Array.isArray(f.same) && f.same.every(s => typeof s === 'string' && /^[a-z][\w-]*:\S+$/.test(s)))) bad('"same" lists IDs such as "osm:way/123" or "gers:..."')
    if (f.kind === 'building' && !f.same?.length) warnings.push(`${where}: no ID in "same", so it is matched by its outline alone`)

    const proof = (c, what) => {
      if (!EVIDENCE.includes(c.evidence)) bad(`${what}: "evidence" must be one of ${EVIDENCE.join(', ')}`)
      else summary.evidence[c.evidence] = (summary.evidence[c.evidence] ?? 0) + 1
      const s = sources.get(c.source)
      if (!s) bad(`${what}: source "${c.source}" is not in the manifest`)
      else used.add(c.source)
      if (['surveyed', 'measured', 'mapped'].includes(c.evidence) && s?.own && !isText(s.method)) bad(`${what}: "${c.evidence}" from own work needs a "method" at its source, or call it observed, inferred or invented`)
      if (c.observed !== undefined && !isDate(c.observed)) bad(`${what}: "observed" is a date such as 2024 or 2024-05-31`)
      if (c.observed === undefined && c.evidence !== 'invented') warnings.push(`${where}: ${what}: no "observed" date, so any dated claim wins over it`)
    }
    if (f.claims !== undefined && !Array.isArray(f.claims)) bad('"claims" is a list')
    let height
    for (const c of Array.isArray(f.claims) ? f.claims : []) {
      if (!isObject(c)) { bad('a claim is not an object'); continue }
      summary.claims++
      const rule = Object.hasOwn(PROPERTIES, c.property) && PROPERTIES[c.property]
      if (!rule) { bad(`property "${c.property}" is unknown. Known: ${Object.keys(PROPERTIES).join(', ')}`); continue }
      if (!rule[1](c.value)) bad(`${c.property}: ${JSON.stringify(c.value)} should be ${rule[0]}`)
      else if (c.property === 'height') height = c.value
      proof(c, c.property)
    }
    if (!f.model) { if (!f.claims?.length) bad('says nothing: no claims and no model'); continue }

    const m = f.model
    if (!isObject(m) || !isText(m.file) || !/^models\/[\w.-]+\.glb$/.test(m.file)) { bad('"model.file" must be models/<name>.glb'); continue }
    summary.models++
    proof(m, 'model')
    if (!LICENCES.model.includes(m.licence)) bad(`model: licence "${m.licence}" can't be used. Models need ${LICENCES.model.join(' or ')}`)
    if (!isPlace(m.at) || m.at.length !== 2) { bad('"model.at" must be [latitude, longitude] of the model\'s origin'); continue }
    if (!Number.isFinite(m.heading)) bad('"model.heading" is missing: degrees clockwise from north to which the model\'s -Z points, 0 if it is already aligned')
    if (m.base !== 'ground' && !(Number.isFinite(m.base?.height) && isText(m.base?.datum))) bad('"model.base" is "ground" if y = 0 is the ground, or {"height", "datum"} for the height of y = 0 above the sea, such as {"height": 408.1, "datum": "LN02"}')
    const glb = file(m.file)
    if (!glb) { bad(`${m.file} is missing`); continue }
    shown.add(m.file)
    if (glb.size > LIMITS.model) { bad(`${m.file} is over 20 MB`); continue }
    let shape
    try { shape = read(await readFile(glb.path)) } catch (e) {
      if (!(e instanceof Bad)) throw e
      bad(`${m.file}: ${e.message}`)
      continue
    }
    summary.triangles += shape.triangles.length
    if (shape.triangles.length > LIMITS.triangles) bad(`${m.file}: ${shape.triangles.length} triangles, at most ${LIMITS.triangles}`)
    const strange = shape.materials.filter(name => !Object.hasOwn(MATERIALS, name.split('.')[0]))
    if (strange.length) bad(`${m.file}: materials ${strange.map(n => `"${n}"`).join(', ')} are not shared ones. Name each after what it is, such as brick or "brick.red". See: many-town materials`)

    // Model axes: x east, y up, z south at heading 0.
    const [ox, oy] = to(m.at[0], m.at[1]), turn = (m.heading || 0) * Math.PI / 180
    const flat = ([x, , z]) => [ox + x * Math.cos(turn) - z * Math.sin(turn), oy - x * Math.sin(turn) - z * Math.cos(turn)]
    let [low, high, left, right, down, up] = [Infinity, -Infinity, Infinity, -Infinity, Infinity, -Infinity]
    for (const t of shape.triangles) for (const p of t) {
      const [x, y] = flat(p)
      low = Math.min(low, p[1]); high = Math.max(high, p[1])
      left = Math.min(left, x); right = Math.max(right, x); down = Math.min(down, y); up = Math.max(up, y)
    }
    const tall = m.base === 'ground' ? high : high - low
    if (m.base === 'ground' && (low > 1 || low < -30)) bad(`${m.file}: its lowest point is ${low.toFixed(1)} m from the ground`)
    if (height !== undefined && Math.abs(tall - height) > Math.max(2, height * 0.1)) bad(`${m.file}: ${tall.toFixed(1)} m tall, but "height" says ${height}. Wrong unit, wrong axis up, or a wrong claim`)
    if (!ring) continue
    const cover = overlap(shape.triangles.map(t => t.map(flat)), ring)
    const [cx, cy] = centre(ring)
    if (cover.outline < 0.5) bad(`${m.file}: covers ${Math.round(cover.outline * 100)}% of the outline. Its middle lies ${((left + right) / 2 - cx).toFixed(1)} m east and ${((down + up) / 2 - cy).toFixed(1)} m north of the outline's, its size is ${(right - left).toFixed(1)} × ${(up - down).toFixed(1)} m. Check origin, heading, mirrored axes and unit`)
    else if (cover.outline < 0.85 || cover.model < 0.7) warnings.push(`${where}: ${m.file} covers ${Math.round(cover.outline * 100)}% of the outline, and ${Math.round(cover.model * 100)}% of it lies inside`)
  }
  if (!summary.features) errors.push('features.jsonl: empty')
  for (const f of files) if (f.name.startsWith('models/') && !shown.has(f.name)) warnings.push(`${f.name}: no feature uses it`)
  for (const id of sources.keys()) if (!used.has(id)) warnings.push(`manifest.json: source "${id}" is never used`)
  summary.sources = used.size
  return done()
}

const centre = ring => {
  const xs = ring.map(p => p[0]), ys = ring.map(p => p[1])
  return [(Math.min(...xs) + Math.max(...xs)) / 2, (Math.min(...ys) + Math.max(...ys)) / 2]
}

/** Shares of the outline under the model and of the model over the outline, on a grid. */
function overlap(triangles, ring) {
  const points = [...ring, ...triangles.flat()], N = 96
  let [x0, y0, x1, y1] = [Infinity, Infinity, -Infinity, -Infinity]
  for (const [x, y] of points) { x0 = Math.min(x0, x); y0 = Math.min(y0, y); x1 = Math.max(x1, x); y1 = Math.max(y1, y) }
  const step = Math.max(x1 - x0, y1 - y0) / N || 1, roof = new Uint8Array(N * N)
  const cell = v => Math.min(N - 1, Math.max(0, Math.floor(v)))
  for (const t of triangles) {
    const size = area(t)
    if (Math.abs(size) < 1e-9) continue
    const [xs, ys] = [t.map(p => p[0]), t.map(p => p[1])]
    for (let j = cell((Math.min(...ys) - y0) / step); j <= cell((Math.max(...ys) - y0) / step); j++)
      for (let i = cell((Math.min(...xs) - x0) / step); i <= cell((Math.max(...xs) - x0) / step); i++)
        if (!roof[j * N + i] && inside([x0 + (i + 0.5) * step, y0 + (j + 0.5) * step], t)) roof[j * N + i] = 1
  }
  let [both, outline, model] = [0, 0, 0]
  for (let j = 0; j < N; j++) for (let i = 0; i < N; i++) {
    const o = inside([x0 + (i + 0.5) * step, y0 + (j + 0.5) * step], ring), m = roof[j * N + i]
    outline += o; model += m; both += o && m
  }
  return { outline: outline ? both / outline : 0, model: model ? both / model : 0 }
}
