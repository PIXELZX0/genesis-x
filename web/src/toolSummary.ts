/** One line saying what a tool call does, for headers and lists. */
export function toolSummary(name: string, input: Record<string, unknown>): string {
  const s = (k: string) => (typeof input[k] === 'string' ? (input[k] as string) : '')
  if (name === 'bash') return s('command')
  if (name === 'script') return ['tools', 'skills'].flatMap((k) => (Array.isArray(input[k]) ? (input[k] as string[]) : [])).join(', ')
  if (name === 'mcp') return [s('command'), input.args ? JSON.stringify(input.args) : ''].filter(Boolean).join(' ')
  if (name === 'memory') return [s('action'), s('name') || s('query')].filter(Boolean).join(' ')
  if (name === 'long_term_memory') return s('action')
  if (name === 'session_history') return [s('action'), s('query') || s('session_id')].filter(Boolean).join(' ')
  if (name === 'tool_output') return s('pattern')
  if (['read_file', 'write_file', 'edit_file'].includes(name)) return s('path')
  if (name === 'send_email') {
    const to = ['to', 'cc', 'bcc'].flatMap((k) => (Array.isArray(input[k]) ? (input[k] as string[]) : []))
    return [to.join(', '), s('subject')].filter(Boolean).join(' · ')
  }
  if (name === 'read_email') {
    const n = (k: string) => (typeof input[k] === 'number' ? String(input[k]) : '')
    return [s('action') || 'list', s('folder'), n('uid'), s('from') || s('subject') || s('text'), input.unread ? 'unread' : ''].filter(Boolean).join(' ')
  }
  if (name === 'create_computer' || name === 'destroy_computer') return s('name') || s('computer')
  if (name === 'glob' || name === 'grep') return s('pattern')
  if (name === 'transfer_file') return `${s('computer') ? `${s('computer')}:` : ''}${s('path')} → ${s('to_computer')}:${s('to_path') || '~'}`
  if (name === 's3') return [s('action'), [s('bucket'), s('key') || s('prefix')].filter(Boolean).join('/'), s('path') && `· ${s('path')}`].filter(Boolean).join(' ')
  if (name === 'request_secret') return [s('kind') === 'api_key' ? 'API key' : 'login', s('name'), Array.isArray(input.sites) ? (input.sites as string[]).join(', ') : ''].filter(Boolean).join(' · ')
  if (name === 'request_takeover') return s('reason')
  if (name === 'widget') return [s('action'), s('name') || s('id')].filter(Boolean).join(' · ')
  if (name === 'update_plan') {
    const steps = Array.isArray(input.steps) ? (input.steps as { status?: string }[]) : []
    return [s('goal'), steps.length ? `${steps.filter((x) => x.status === 'done').length}/${steps.length}` : ''].filter(Boolean).join(' · ')
  }
  if (name === 'artifact') return [s('action'), s('title') || s('id')].filter(Boolean).join(' ')
  if (name === 'message') return s('action') === 'list' ? 'list' : [s('to'), s('text')].filter(Boolean).join(' · ')
  if (name === 'message_agent') return [s('agent'), s('message')].filter(Boolean).join(' · ')
  if (name === 'user_browser') return [s('action'), s('url') || s('text') || s('value') || s('key') || (typeof input.ref === 'number' ? `[${input.ref}]` : '')].filter(Boolean).join(' ')
  if (name === 'browser' || name === 'computer') return [s('action'), s('url') || s('selector') || s('text') || s('keys') || (input.x != null ? `${input.x},${input.y}` : '')].filter(Boolean).join(' ')
  return ''
}
