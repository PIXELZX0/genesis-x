// Writes app/src/main/assets/widget-icons.json: the lucide icons the panel draws widget
// layouts' icons with (web/src/components/widget/icons.ts), as SVG path data on a 24×24
// grid, for the Android widgets to stroke on a Canvas. Run from web/ after npm ci:
//   node ../android/tools/widget-icons.mjs
import * as lucide from 'lucide-react'
import { readFileSync, writeFileSync } from 'node:fs'
import { fileURLToPath } from 'node:url'
import { dirname, join } from 'node:path'

const here = dirname(fileURLToPath(import.meta.url))
const src = readFileSync(join(here, '../../web/src/components/widget/icons.ts'), 'utf8')
const map = src.slice(src.indexOf('= {', src.indexOf('ICONS')))
const pairs = [...map.matchAll(/(\w+): (\w+)/g)]

const n = (v) => Number(v)
function toPath([tag, a]) {
  switch (tag) {
    case 'path': return a.d
    case 'line': return `M${a.x1} ${a.y1}L${a.x2} ${a.y2}`
    case 'polyline': case 'polygon': {
      const p = a.points.trim().split(/[\s,]+/)
      let d = `M${p[0]} ${p[1]}`
      for (let i = 2; i < p.length; i += 2) d += `L${p[i]} ${p[i + 1]}`
      return tag === 'polygon' ? d + 'Z' : d
    }
    case 'circle': {
      const [cx, cy, r] = [n(a.cx), n(a.cy), n(a.r)]
      return `M${cx - r} ${cy}a${r} ${r} 0 1 0 ${2 * r} 0a${r} ${r} 0 1 0 ${-2 * r} 0`
    }
    case 'ellipse': {
      const [cx, cy, rx, ry] = [n(a.cx), n(a.cy), n(a.rx), n(a.ry)]
      return `M${cx - rx} ${cy}a${rx} ${ry} 0 1 0 ${2 * rx} 0a${rx} ${ry} 0 1 0 ${-2 * rx} 0`
    }
    case 'rect': {
      const [x, y, w, h] = [n(a.x), n(a.y), n(a.width), n(a.height)]
      const r = Math.min(n(a.rx ?? a.ry ?? 0), w / 2, h / 2)
      if (!r) return `M${x} ${y}h${w}v${h}h${-w}Z`
      return `M${x + r} ${y}h${w - 2 * r}a${r} ${r} 0 0 1 ${r} ${r}v${h - 2 * r}a${r} ${r} 0 0 1 ${-r} ${r}h${-(w - 2 * r)}a${r} ${r} 0 0 1 ${-r} ${-r}v${-(h - 2 * r)}a${r} ${r} 0 0 1 ${r} ${-r}Z`
    }
    default: throw new Error(`unknown element ${tag}`)
  }
}

// Each component name and the icon file it comes from (names have aliases).
const index = readFileSync(fileURLToPath(import.meta.resolve('lucide-react/dist/esm/lucide-react.mjs')), 'utf8')
const files = {}
for (const m of index.matchAll(/export \{([^}]*)\} from '\.\/icons\/([\w-]+)\.mjs'/g)) {
  for (const a of m[1].matchAll(/default as (\w+)/g)) files[a[1]] = m[2]
}

const out = {}
for (const [, key, comp] of pairs) {
  if (!lucide[comp] || !files[comp]) throw new Error(`lucide has no ${comp}`)
  const mod = await import(`lucide-react/dist/esm/icons/${files[comp]}.mjs`)
  const node = mod?.__iconData?.node
  if (!node) throw new Error(`no icon data for ${comp}`)
  out[key] = node.map(toPath)
}

const file = join(here, '../app/src/main/assets/widget-icons.json')
writeFileSync(file, JSON.stringify(out) + '\n')
console.log(`${Object.keys(out).length} icons → ${file}`)
