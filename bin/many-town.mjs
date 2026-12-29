#!/usr/bin/env node
import { check } from '../src/check.mjs'
import { MATERIALS } from '../src/rules.mjs'

const [command, folder = 'map-package'] = process.argv.slice(2)
if (command === 'materials') {
  for (const [name, about] of Object.entries(MATERIALS)) console.log(`${name.padEnd(12)} ${about}`)
} else if (command === 'check') {
  const { errors, warnings, summary } = await check(folder)
  for (const w of warnings) console.log(`warning  ${w}`)
  for (const e of errors) console.log(`ERROR    ${e}`)
  console.log(JSON.stringify(summary))
  console.log(errors.length ? `${errors.length} to repair, then run this again.` : 'Ready. Nothing has been uploaded.')
  process.exitCode = errors.length ? 1 : 0
} else {
  console.log('many-town check [folder]   checks a package, offline\nmany-town materials        lists the shared materials')
  process.exitCode = command ? 1 : 0
}
