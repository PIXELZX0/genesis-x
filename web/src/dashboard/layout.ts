import type { DashboardLayout } from '../api'

/** What everyone sees who changed nothing. */
export const STANDARD: DashboardLayout = { main: ['needs', 'working', 'recent'], side: ['workspace', 'nodes', 'tokens'], composer: true }

export type Column = 'main' | 'side'

export const placed = (d: DashboardLayout) => [...d.main, ...d.side]

export function without(d: DashboardLayout, id: string): DashboardLayout {
  return { ...d, main: d.main.filter((b) => b !== id), side: d.side.filter((b) => b !== id) }
}

/** Puts a block at a place of a column, taking it from where it was. `at` counts without it. */
export function placeAt(d: DashboardLayout, id: string, column: Column, at: number): DashboardLayout {
  const rest = without(d, id)
  const list = [...rest[column]]
  list.splice(Math.max(0, at), 0, id)
  return { ...rest, [column]: list }
}

export const same = (a: DashboardLayout, b: DashboardLayout) => a.composer === b.composer && a.main.join('\n') === b.main.join('\n') && a.side.join('\n') === b.side.join('\n')
