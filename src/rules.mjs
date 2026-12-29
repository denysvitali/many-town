// What a package may say. PROMPT.md explains it to agents.
export const FORMAT = 1

export const EVIDENCE = ['surveyed', 'measured', 'mapped', 'observed', 'inferred', 'invented']
export const KINDS = ['building', 'bridge', 'wall', 'tree', 'furniture', 'street', 'area', 'other']

/** Property: what a good value is, for the message, and the test. */
const number = (from, to) => v => typeof v === 'number' && v >= from && v <= to
const text = v => typeof v === 'string' && v.length > 0 && v.length <= 200
const colour = v => typeof v === 'string' && /^#[0-9a-f]{6}$/i.test(v)
export const PROPERTIES = {
  name: ['a text', text],
  height: ['metres from the ground to the top, 0 to 1000', number(0, 1000)],
  levels: ['storeys, 0 to 200', number(0, 200)],
  'roof.shape': ['flat, gabled, hipped, pyramidal, dome, round, skillion or mansard', v => ['flat', 'gabled', 'hipped', 'pyramidal', 'dome', 'round', 'skillion', 'mansard'].includes(v)],
  'roof.colour': ['#rrggbb', colour],
  'roof.material': ['a shared material', v => v in MATERIALS],
  'wall.colour': ['#rrggbb', colour],
  'wall.material': ['a shared material', v => v in MATERIALS],
  'ground.use': ['a text such as shop or cafe', text],
  built: ['a year', v => Number.isInteger(v) && v >= -5000 && v <= 2100],
  gone: ['true, if it no longer stands', v => v === true],
  lanes: ['1 to 30', v => Number.isInteger(v) && v >= 1 && v <= 30],
  width: ['metres, 0 to 200', number(0, 200)],
  species: ['a scientific name', text],
}

export const MATERIALS = {
  brick: 'fired bricks in courses', stone: 'cut blocks', rubble: 'rough, unequal stones', marble: 'polished stone with veins',
  plaster: 'render or stucco, painted', concrete: 'cast', formwork: 'concrete with the marks of boards', metal: 'sheet or frame',
  timber: 'planks and beams', glass: 'clear, with rooms behind', frosted: 'glass that only lets light through', tiles: 'ceramic on a wall',
  'roof-tiles': 'clay tiles', slate: 'thin stone shingles', membrane: 'flat roofs', thatch: 'straw or reed', fabric: 'awnings and sails',
  asphalt: 'streets', paving: 'slabs and setts', gravel: 'loose stones', grass: 'lawn', soil: 'earth', water: 'any surface of it',
  paint: 'markings and murals', lamp: 'gives light at night',
}

/** Licences by SPDX name: what they may cover. */
export const LICENCES = {
  model: ['CC0-1.0', 'CC-BY-4.0'],
  claim: ['CC0-1.0', 'CC-BY-4.0', 'ODbL-1.0', 'CDLA-Permissive-2.0', 'PDDL-1.0', 'public-domain'],
}
/** Open national terms: accepted with a link, then read by a person. */
export const OTHER = /^LicenseRef-[A-Za-z0-9.-]+$/

export const CLOSED = [
  [/\bgoogle\b(?!.*open[ -]?buildings)|street ?view|\bgmaps\b/i, 'Google Maps, Earth and Street View may not be used as a source, not even to look and copy'],
  [/\b(bing|virtual ?earth)\b/i, 'Bing imagery may not be used as a source here'],
  [/\bapple (maps|look ?around)\b/i, 'Apple Maps may not be used as a source'],
  [/\byandex\b/i, 'Yandex Maps may not be used as a source'],
  [/\b(sketchfab|turbosquid|cgtrader|quixel|megascans|fab\.com)\b/i, 'models and textures from a marketplace stay out unless they are CC0 or CC BY and their author is the source'],
]

export const LIMITS = { features: 200_000, line: 1_000_000, model: 20_000_000, triangles: 260_000, total: 500_000_000 }
