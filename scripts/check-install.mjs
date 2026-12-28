// Packs the published files, installs them in an empty folder and converts an image there.
// Run after `napi build` and `napi create-npm-dirs`.
import assert from 'node:assert/strict'
import { execFileSync, execSync } from 'node:child_process'
import { copyFileSync, existsSync, mkdtempSync, readdirSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { bmp } from '../__test__/helpers.mjs'

const platform = readdirSync('npm').find((name) => existsSync(`img-converter.${name}.node`))
assert.ok(platform, 'no built binary matches a folder in npm/')
const binary = `img-converter.${platform}.node`
copyFileSync(binary, join('npm', platform, binary))

const dir = mkdtempSync(join(tmpdir(), 'check-install-'))
try {
  for (const source of ['.', `./npm/${platform}`]) {
    execSync(`npm pack ${source} --pack-destination "${dir}" --ignore-scripts --silent`)
  }
  const tarballs = readdirSync(dir).map((name) => `./${name}`)
  assert.equal(tarballs.length, 2)
  writeFileSync(join(dir, 'package.json'), '{ "private": true }')
  execSync(`npm install ${tarballs.join(' ')} --omit=optional --no-audit --no-fund --silent`, { cwd: dir })

  writeFileSync(join(dir, 'in.bmp'), bmp(40, 30, (x, y) => [x, y, 0]))
  const use = `new Img('in.bmp').resize({ width: 20 }).webp().toBuffer()
    .then((out) => new Img(out).metadata()).then((info) => console.log(JSON.stringify(info)))`
  writeFileSync(join(dir, 'a.cjs'), `const { Img } = require('@jobkhy/img-converter')\n${use}`)
  writeFileSync(join(dir, 'b.mjs'), `import { Img } from '@jobkhy/img-converter'\n${use}`)
  for (const file of ['a.cjs', 'b.mjs']) {
    const info = JSON.parse(execFileSync(process.execPath, [file], { cwd: dir, encoding: 'utf8' }))
    assert.deepEqual(info, { width: 20, height: 15, format: 'webp', hasAlpha: false })
    console.log(`${platform} ${file}: ok`)
  }
} finally {
  rmSync(dir, { recursive: true, force: true })
}
