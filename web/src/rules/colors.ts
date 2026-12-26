/** One colour per output, on ports, wires and labels alike. */
export function portColor(port: string) {
  if (port === 'fail') return 'var(--color-err)'
  if (port === 'limit') return 'var(--color-warn)'
  if (port === 'out' || port === 'else') return 'var(--color-fg-3)'
  return 'var(--color-run)'
}

/** Tells providers apart on the canvas: the same one has the same colour everywhere. */
const TINTS = ['#a78bfa', '#2dd4bf', '#f472b6', '#a3e635', '#38bdf8', '#fb923c', '#e879f9', '#facc15']

export function tintOf(providers: { id: string }[], id: string) {
  const i = providers.findIndex((p) => p.id === id)
  return i < 0 ? 'var(--color-err)' : TINTS[i % TINTS.length]
}
