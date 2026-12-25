import { useId } from 'react'
import { useQuery } from '@tanstack/react-query'
import { Pipette } from 'lucide-react'
import { api, type Agent } from '../api'
import { useOrg } from '../ctx'
import { t } from '../i18n'
import { ColorWell } from './ColorWell'
import { Select, type SelectProps } from './Select'
import { cx } from './ui'

/** The characters agents appear as, in the server's order (rendered by design/characters). */
export const CHARACTERS = ['exi', 'nova', 'puff', 'dew', 'tofu', 'mochi', 'boo', 'bean'] as const
export type CharacterId = (typeof CHARACTERS)[number]

const files = import.meta.glob<string>('../assets/characters/*.webp', { eager: true, query: '?url', import: 'default' })
const src = (name: string) => files[`../assets/characters/${name}.webp`]
const known = (c?: string | null): CharacterId => CHARACTERS.find((x) => x === c) ?? 'exi'

export const characterName = (c: string) => t(`character.${known(c)}`)

/** Each character's own colour, used until someone picks another. */
const OWN: Record<CharacterId, string> = { exi: '#f5402c', nova: '#ffc21a', puff: '#afcbff', dew: '#16b8d8', tofu: '#f1dfc0', mochi: '#ff8db4', boo: '#9a7bff', bean: '#2fbf8f' }
const COLORS = [
  ['red', '#f5402c'],
  ['orange', '#ff8a3d'],
  ['yellow', '#ffc21a'],
  ['green', '#2fbf8f'],
  ['cyan', '#16b8d8'],
  ['blue', '#4f8dff'],
  ['sky', '#afcbff'],
  ['purple', '#9a7bff'],
  ['pink', '#ff8db4'],
  ['cream', '#f1dfc0'],
  ['white', '#f7f7f7'],
  ['black', '#2a2a30'],
] as const
type ColorName = 'own' | (typeof COLORS)[number][0]

/** The colour matrix that turns a paint map into a character of this colour (see
 *  design/characters/render.c): channel = 1.25 * body * R + G + eyes * B. */
function paint(color: string) {
  const rgb = (h: string) => [1, 3, 5].map((i) => parseInt(h.slice(i, i + 2), 16) / 255)
  const body = rgb(color)
  const [r, g, b] = body.map((x) => (x <= 0.04045 ? x / 12.92 : ((x + 0.055) / 1.055) ** 2.4))
  // Dark eyes do not show on a dark body.
  const eyes = rgb(0.2126 * r + 0.7152 * g + 0.0722 * b < 0.05 ? '#f4efe8' : '#17131a')
  return [...body.map((x, i) => `${(1.25 * x).toFixed(4)} 1 ${eyes[i].toFixed(4)} 0 0`), '0 0 0 1 0'].join(' ')
}

/** A character, in its own colour unless given another. It blinks at 28 px and up, and bobs while `working`. */
export function Character({ character, color, size = 28, working, className }: { character?: string | null; color?: string | null; size?: number; working?: boolean; className?: string }) {
  const c = known(character)
  const id = useId()
  return (
    <span style={{ width: size, height: size }} className={cx('character relative inline-block shrink-0', working && 'character-working', className)} aria-hidden>
      <svg width="0" height="0" className="absolute">
        <filter id={id} x="0" y="0" width="1" height="1" colorInterpolationFilters="sRGB">
          <feColorMatrix values={paint(color ?? OWN[c])} />
        </filter>
      </svg>
      <span className="relative block size-full" style={{ filter: `url("#${id}")` }}>
        <img src={src(c)} width={size} height={size} alt="" draggable={false} className="block size-full" />
        {size >= 28 && <img src={src(`${c}-blink`)} width={size} height={size} alt="" draggable={false} className="character-blink absolute inset-0 size-full" style={{ animationDelay: `-${CHARACTERS.indexOf(c) * 0.7}s` }} />}
      </span>
    </span>
  )
}

/** The character of an agent known only by its id, from the organization's agents. */
export function AgentCharacter({ id, size, working, className }: { id?: string | null; size?: number; working?: boolean; className?: string }) {
  const { org } = useOrg()
  const agents = useQuery({ queryKey: ['agents', org.id], queryFn: () => api<Agent[]>(`/api/orgs/${org.id}/agents`), staleTime: 30000 })
  // Nothing to show yet: keep the space, rather than flash another character.
  if (!agents.data && !agents.error) return <span style={{ width: size ?? 28, height: size ?? 28 }} className={cx('inline-block shrink-0', className)} />
  const a = agents.data?.find((a) => a.id === id)
  return <Character character={a?.character} color={a?.character_color} size={size} working={working} className={className} />
}

/** A dropdown of agents, each with its character. `none` is the choice of no agent, when there is one. */
export function AgentSelect({ agents, none, ...p }: Omit<SelectProps<string>, 'options' | 'search'> & { agents: Agent[]; none?: string }) {
  const options = agents.map((a) => ({ value: a.id, label: a.name, icon: <Character character={a.character} color={a.character_color} size={20} /> }))
  return <Select {...p} search options={none === undefined ? options : [{ value: '', label: none }, ...options]} />
}

export function CharacterPicker({ value, color, onChange, disabled }: { value: string; color?: string | null; onChange: (c: CharacterId) => void; disabled?: boolean }) {
  return (
    <div role="radiogroup" aria-label={t('agent.character')} className="flex flex-wrap gap-2">
      {CHARACTERS.map((c) => (
        <button
          key={c}
          type="button"
          role="radio"
          aria-checked={c === value}
          aria-label={characterName(c)}
          title={characterName(c)}
          disabled={disabled}
          onClick={() => onChange(c)}
          className={cx('flex size-14 items-center justify-center rounded-ui border', !disabled && 'cursor-pointer', c === value ? 'border-ink bg-raised' : cx('border-line', disabled ? 'opacity-50' : 'hover:border-line-strong hover:bg-raised/60'))}
        >
          <Character character={c} color={color} size={42} />
        </button>
      ))}
    </div>
  )
}

const swatch = (on: boolean, disabled?: boolean) =>
  cx('relative flex size-7 items-center justify-center rounded-full outline-2 outline-offset-2', on ? 'outline outline-ink' : 'outline-transparent', disabled ? 'opacity-50' : 'cursor-pointer')

/** The character's colour: its own, one of ours, or any other. */
export function ColorPicker({ character, value, onChange, disabled }: { character: string; value: string | null; onChange: (c: string | null) => void; disabled?: boolean }) {
  const own = OWN[known(character)]
  const options: [ColorName, string | null, string][] = [['own', null, own], ...COLORS.filter(([, c]) => c !== own).map(([n, c]): [ColorName, string, string] => [n, c, c])]
  // Its own colour picked by value, as when the character changed after the colour, is the first swatch.
  const now = value === own ? null : value
  const custom = now !== null && !options.some(([, c]) => c === now)
  return (
    <div role="radiogroup" aria-label={t('color.label')} className="flex flex-wrap items-center gap-2.5 py-1 pl-0.5">
      {options.map(([name, c, shown]) => (
        <button
          key={name}
          type="button"
          role="radio"
          aria-checked={c === now}
          aria-label={t(`color.${name}`)}
          title={t(`color.${name}`)}
          disabled={disabled}
          onClick={() => onChange(c)}
          className={swatch(c === now, disabled)}
          style={{ background: shown }}
        />
      ))}
      <ColorWell label={t('color.custom')} value={value ?? own} disabled={disabled} onChange={onChange} className={swatch(custom, disabled)} style={{ background: custom ? now : 'conic-gradient(#f5402c, #ffc21a, #2fbf8f, #16b8d8, #4f8dff, #9a7bff, #ff8db4, #f5402c)' }}>
        <Pipette size={13} strokeWidth={2.5} className={custom ? 'text-white mix-blend-difference' : 'text-black'} />
      </ColorWell>
    </div>
  )
}
