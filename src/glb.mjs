// Reads what a check needs from a GLB, trusting nothing in it.
const SIZE = { 5121: 1, 5123: 2, 5125: 4, 5126: 4 }
// Those that only change how a surface looks. Compressed geometry can't be
// measured here and isn't accepted yet.
const HARMLESS = /^(KHR_(materials_\w+|texture_transform|mesh_quantization)|EXT_texture_webp)$/

export class Bad extends Error {}
const must = (ok, text) => { if (!ok) throw new Bad(text) }

const mul = (a, b) => Array.from({ length: 16 }, (_, i) => {
  const [r, c] = [i % 4, i >> 2]
  return a[r] * b[c * 4] + a[r + 4] * b[c * 4 + 1] + a[r + 8] * b[c * 4 + 2] + a[r + 12] * b[c * 4 + 3]
})

function local(node) {
  if (node.matrix) { must(node.matrix.length === 16, 'a node matrix has not 16 numbers'); return node.matrix }
  const [[x, y, z, w], [a, b, c], [t, u, v]] = [node.rotation ?? [0, 0, 0, 1], node.scale ?? [1, 1, 1], node.translation ?? [0, 0, 0]]
  return [
    (1 - 2 * (y * y + z * z)) * a, 2 * (x * y + z * w) * a, 2 * (x * z - y * w) * a, 0,
    2 * (x * y - z * w) * b, (1 - 2 * (x * x + z * z)) * b, 2 * (y * z + x * w) * b, 0,
    2 * (x * z + y * w) * c, 2 * (y * z - x * w) * c, (1 - 2 * (x * x + y * y)) * c, 0,
    t, u, v, 1]
}

/** Triangles with their places in metres, and the names of the materials used. */
export function read(bytes, limit = 2_000_000) {
  const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength)
  must(bytes.length >= 20 && view.getUint32(0, true) === 0x46546c67, 'not a GLB file')
  must(view.getUint32(4, true) === 2, 'not glTF 2.0')
  must(view.getUint32(8, true) === bytes.length, 'the length in the header is wrong')
  let json, bin
  for (let at = 12; at < bytes.length;) {
    must(at + 8 <= bytes.length, 'a chunk is cut off')
    const [size, kind] = [view.getUint32(at, true), view.getUint32(at + 4, true)]
    must(at + 8 + size <= bytes.length, 'a chunk is cut off')
    const part = bytes.subarray(at + 8, at + 8 + size)
    if (kind === 0x4e4f534a) try { json = JSON.parse(new TextDecoder().decode(part)) } catch { throw new Bad('its JSON is broken') }
    if (kind === 0x004e4942) bin ??= part
    at += 8 + size
  }
  must(json && typeof json === 'object', 'no JSON chunk')
  const odd = [...(json.extensionsUsed ?? []), ...(json.extensionsRequired ?? [])].filter(e => !HARMLESS.test(e))
  must(!odd.length, `uses ${[...new Set(odd)].join(', ')}. Export without compression and without this extension`)
  for (const part of [...(json.buffers ?? []), ...(json.images ?? [])]) must(part.uri === undefined, 'points to a file or address outside. Embed everything')
  must(!json.skins?.length && !json.animations?.length, 'has bones or animations. Only what stands still belongs on the map')

  const data = bin && new DataView(bin.buffer, bin.byteOffset, bin.byteLength)
  const column = (index, parts) => {
    const a = json.accessors?.[index], b = json.bufferViews?.[a?.bufferView], size = SIZE[a?.componentType]
    must(a && b && size && !a.sparse, 'geometry in a form that cannot be read (sparse, signed or missing)')
    must(data && Number.isInteger(a.count) && a.count >= 0 && a.count <= limit * 3, 'too much or missing geometry')
    must(parts === 1 ? a.type === 'SCALAR' : a.type === 'VEC3' && a.componentType === 5126, 'positions must be VEC3 of 32 bit floats')
    const step = b.byteStride ?? size * parts, from = (b.byteOffset ?? 0) + (a.byteOffset ?? 0)
    must(from >= 0 && step >= size * parts && (!a.count || from + step * (a.count - 1) + size * parts <= data.byteLength), 'geometry outside of the file')
    const get = { 1: 'getUint8', 2: 'getUint16', 4: parts === 3 ? 'getFloat32' : 'getUint32' }[size]
    return { count: a.count, at: (i, k = 0) => data[get](from + i * step + k * size, true) }
  }

  const triangles = [], materials = new Set()
  const visit = (index, parent, depth) => {
    const node = json.nodes?.[index]
    must(node && depth < 64, 'the node tree is broken')
    const m = mul(parent, local(node))
    for (const p of node.mesh === undefined ? [] : json.meshes?.[node.mesh]?.primitives ?? []) {
      must((p.mode ?? 4) === 4, 'only plain triangles')
      const pos = column(p.attributes?.POSITION, 3), idx = p.indices === undefined ? null : column(p.indices, 1)
      const count = idx?.count ?? pos.count
      must(triangles.length + count / 3 <= limit, `more than ${limit} triangles`)
      const corner = i => {
        const k = idx ? idx.at(i) : i
        must(k < pos.count, 'an index points nowhere')
        const [x, y, z] = [pos.at(k), pos.at(k, 1), pos.at(k, 2)]
        const out = [0, 1, 2].map(r => m[r] * x + m[r + 4] * y + m[r + 8] * z + m[r + 12])
        must(out.every(Number.isFinite), 'a corner is not a number')
        return out
      }
      for (let i = 0; i + 2 < count; i += 3) triangles.push([corner(i), corner(i + 1), corner(i + 2)])
      materials.add(json.materials?.[p.material]?.name ?? '')
    }
    for (const child of node.children ?? []) visit(child, m, depth + 1)
  }
  const one = [1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1]
  for (const root of json.scenes?.[json.scene ?? 0]?.nodes ?? []) visit(root, one, 0)
  must(triangles.length, 'has no triangles in its scene')
  return { triangles, materials: [...materials] }
}
