export interface PageArgs {
  /** Where the page has to be: it may have gone elsewhere since the person's answer was checked. */
  host: string
  ref?: number
  text?: string
  append?: boolean
  submit?: boolean
  value?: string
  key?: string
  direction?: string
}
export interface PageResult {
  error?: string
  text?: string
  /** A link that opens a tab: the extension opens it, since pages may not without a real click. */
  open?: string
}

/**
 * Runs inside a page, in the extension's own world. The browser gets this function's source, so
 * it must not use anything outside itself.
 */
export function inPage(op: 'snapshot' | 'text' | 'click' | 'type' | 'select' | 'press' | 'scroll' | 'has', a: PageArgs): PageResult {
  if (location.host !== a.host) return { error: 'The tab went to another site. Take a new snapshot.' }
  const world = globalThis as unknown as { __gxRefs?: { doc: Document; next: number; byRef: Map<number, WeakRef<Element>>; byElement: WeakMap<Element, number> } }
  if (world.__gxRefs?.doc !== document) world.__gxRefs = { doc: document, next: 1, byRef: new Map(), byElement: new WeakMap() }
  const refs = world.__gxRefs!
  const refOf = (e: Element) => {
    let n = refs.byElement.get(e)
    if (!n) {
      n = refs.next++
      refs.byElement.set(e, n)
      refs.byRef.set(n, new WeakRef(e))
    }
    return n
  }
  const tidy = (s: string | null | undefined, max = 200) => {
    const x = (s ?? '').replace(/\s+/g, ' ').trim()
    return x.length > max ? `${x.slice(0, max)}…` : x
  }
  const shown = (e: Element) => {
    if (e.closest('[aria-hidden="true"], [inert]')) return false
    const c = getComputedStyle(e)
    if (c.display === 'contents') return true
    return c.display !== 'none' && c.visibility !== 'hidden' && c.visibility !== 'collapse'
  }
  /** Fields whose value is the person's secret: never read, never written. */
  const secret = (e: Element) => {
    const auto = (e.getAttribute('autocomplete') ?? '').toLowerCase()
    return e instanceof HTMLInputElement && (e.type === 'password' || /password|one-time-code|cc-(number|csc|exp)/.test(auto))
  }
  const byId = (e: Element, attr: string) =>
    (e.getAttribute(attr) ?? '')
      .split(/\s+/)
      .map((id) => id && tidy(document.getElementById(id)?.textContent))
      .filter(Boolean)
      .join(' ')
  /** A label's own words, without the field in it. */
  const words = (l: Element) => {
    const c = l.cloneNode(true) as Element
    c.querySelectorAll('select, textarea, input, button, script, style').forEach((x) => x.remove())
    return c.textContent ?? ''
  }
  const label = (e: Element): string => {
    const own = byId(e, 'aria-labelledby') || tidy(e.getAttribute('aria-label'))
    if (own) return own
    if (e instanceof HTMLInputElement || e instanceof HTMLTextAreaElement || e instanceof HTMLSelectElement) {
      if (e instanceof HTMLInputElement && /^(submit|button|reset)$/.test(e.type)) return tidy(e.value) || e.type
      return tidy([...(e.labels ?? [])].map(words).join(' ')) || tidy(e.getAttribute('placeholder')) || tidy(e.title) || tidy(e.name)
    }
    return tidy((e as HTMLElement).innerText ?? e.textContent) || tidy(e.querySelector('img[alt]')?.getAttribute('alt')) || tidy(e.querySelector('svg title')?.textContent) || tidy(e.getAttribute('title'))
  }
  const ROLES = /^(button|link|checkbox|radio|switch|tab|menuitem|menuitemcheckbox|menuitemradio|option|combobox|textbox|searchbox|slider|spinbutton|treeitem)$/
  const kind = (e: Element): string | null => {
    if (e instanceof HTMLInputElement) return e.type === 'hidden' ? null : /^(submit|button|reset|image)$/.test(e.type) ? 'button' : e.type
    if (e instanceof HTMLTextAreaElement) return 'textarea'
    if (e instanceof HTMLSelectElement) return 'select'
    if (e instanceof HTMLButtonElement) return 'button'
    if (e instanceof HTMLAnchorElement && e.hasAttribute('href')) return 'link'
    if (e.tagName === 'SUMMARY') return 'summary'
    const role = e.getAttribute('role') ?? ''
    if (ROLES.test(role)) return role
    if (e instanceof HTMLElement && e.isContentEditable && !e.parentElement?.isContentEditable) return 'editable'
    if (e.hasAttribute('onclick')) return 'clickable'
    return null
  }

  if (op === 'has') return { text: (document.body?.innerText ?? '').includes(a.text ?? '') ? 'yes' : '' }
  if (op === 'text') return { text: (document.body?.innerText ?? '').replace(/\n{3,}/g, '\n\n').trim() }

  if (op === 'snapshot') {
    const lines: string[] = []
    let line = ''
    const add = (s: string) => {
      if (s) line += line && !/\s$/.test(line) ? ` ${s}` : s
    }
    const end = () => {
      if (line.trim()) lines.push(line.trim())
      line = ''
    }
    const children = (e: Element | ShadowRoot) => {
      const from = e instanceof HTMLSlotElement && e.assignedNodes().length ? e.assignedNodes() : [...(e instanceof Element && e.shadowRoot ? e.shadowRoot : e).childNodes]
      from.forEach(walk)
    }
    const walk = (n: Node) => {
      if (n.nodeType === Node.TEXT_NODE) return add((n.textContent ?? '').replace(/\s+/g, ' ').trim())
      if (!(n instanceof Element) || /^(SCRIPT|STYLE|NOSCRIPT|TEMPLATE|HEAD|SVG|CANVAS|OBJECT)$/i.test(n.tagName) || !shown(n)) return
      const block = !/^(inline|contents)/.test(getComputedStyle(n).display)
      if (n.tagName === 'BR') return end()
      const k = kind(n)
      if (k) {
        if (block && !/^(TD|TH)$/.test(n.parentElement?.tagName ?? '')) end()
        const what = [`[${refOf(n)}] ${k}`, JSON.stringify(label(n))]
        if (n instanceof HTMLInputElement && /^(checkbox|radio)$/.test(n.type)) what.push(n.checked ? '(checked)' : '(not checked)')
        else if (secret(n)) what.push('(secret: only the person fills this in)')
        else if (n instanceof HTMLSelectElement) what.push(`= ${JSON.stringify(tidy(n.selectedOptions[0]?.text))} of ${tidy([...n.options].map((o) => o.text.trim()).join(' | '), 400)}`)
        else if ((n instanceof HTMLInputElement && k !== 'button') || n instanceof HTMLTextAreaElement) n.value && what.push(`= ${JSON.stringify(tidy(n.value, 500))}`)
        for (const s of ['checked', 'selected', 'expanded']) if (n.hasAttribute(`aria-${s}`)) what.push(`(${s}: ${n.getAttribute(`aria-${s}`)})`)
        if ((n as HTMLButtonElement).disabled || n.getAttribute('aria-disabled') === 'true') what.push('(disabled)')
        add(what.join(' '))
        // What it holds that can be used on its own, like the buttons on a card that is a link.
        n.querySelectorAll('a[href], button, input, select, textarea').forEach((c) => c.parentElement?.closest('a[href], button, [role]') === n && walk(c))
        if (block) end()
        return
      }
      if (n instanceof HTMLImageElement) return add(n.alt ? `(image: ${tidy(n.alt)})` : '')
      if (n instanceof HTMLIFrameElement) {
        const at = URL.canParse(n.src) ? new URL(n.src).host : ''
        return add(at ? `(frame from ${at}, not shown)` : '')
      }
      const cell = /^(TD|TH)$/.test(n.tagName)
      if (cell) {
        if (line) line += ' |'
      } else if (block) end()
      const heading = /^H([1-6])$/.exec(n.tagName)
      if (heading) line = `${'#'.repeat(Number(heading[1]))} `
      else if (n.tagName === 'LI') line = '- '
      children(n)
      if (block && !cell) end()
    }
    if (document.body) children(document.body)
    end()
    const more = document.documentElement.scrollHeight - innerHeight - scrollY
    return { text: `${lines.join('\n')}\n(scrolled to ${Math.round(scrollY)} px, ${Math.max(0, Math.round(more))} px below)` }
  }

  const e = a.ref === undefined ? null : refs.byRef.get(a.ref)?.deref()
  if (a.ref !== undefined && !e?.isConnected) return { error: `[${a.ref}] is no longer on the page. Take a new snapshot.` }
  if (!e && op !== 'press' && op !== 'scroll') return { error: `${op} needs a ref from a snapshot.` }
  const name = e ? `[${a.ref}] ${JSON.stringify(tidy(label(e), 80))}` : ''
  if (e && (e as HTMLButtonElement).disabled) return { error: `${name} is disabled.` }

  if (op === 'scroll') {
    if (e) e.scrollIntoView({ block: 'center' })
    else {
      const by = innerHeight * 0.85
      if (a.direction === 'top') scrollTo({ top: 0 })
      else if (a.direction === 'bottom') scrollTo({ top: document.documentElement.scrollHeight })
      else scrollBy({ top: a.direction === 'up' ? -by : by })
    }
    return { text: `Scrolled${e ? ` to ${name}` : ''}; now at ${Math.round(scrollY)} px of ${document.documentElement.scrollHeight}.` }
  }

  const press = (at: Element, key: string) => {
    const init = { key, code: key.length === 1 ? '' : key, bubbles: true, cancelable: true, composed: true }
    const go = at.dispatchEvent(new KeyboardEvent('keydown', init))
    if (go && key === 'Enter') {
      if (at instanceof HTMLInputElement && at.form) at.form.requestSubmit()
      else if (at instanceof HTMLButtonElement || at instanceof HTMLAnchorElement) at.click()
    }
    at.dispatchEvent(new KeyboardEvent('keyup', init))
  }

  if (op === 'press') {
    if (!a.key) return { error: 'press needs a key.' }
    const at = e ?? document.activeElement ?? document.body
    if (secret(at)) return { error: 'That is a secret field. Ask the person to finish this step.' }
    if (e instanceof HTMLElement) e.focus()
    press(at, a.key)
    return { text: `Pressed ${a.key}.` }
  }

  const el = e as HTMLElement
  el.scrollIntoView({ block: 'center' })

  if (op === 'click') {
    if (el instanceof HTMLInputElement && el.type === 'file') return { error: `${name} chooses a file, which only the person can do.` }
    const link = el.closest('a[href]')
    if (link instanceof HTMLAnchorElement && link.target && !/^_(self|top|parent)$/i.test(link.target) && /^https?:$/.test(link.protocol)) return { open: link.href, text: name }
    const r = el.getBoundingClientRect()
    const at = { clientX: r.x + r.width / 2, clientY: r.y + r.height / 2, bubbles: true, cancelable: true, composed: true, view: window }
    const over = document.elementFromPoint(at.clientX, at.clientY)
    const covered = over && !el.contains(over) && !over.contains(el) && !el.shadowRoot?.contains(over)
    el.dispatchEvent(new PointerEvent('pointerdown', { ...at, pointerId: 1, isPrimary: true, button: 0, buttons: 1 }))
    el.dispatchEvent(new MouseEvent('mousedown', { ...at, button: 0, buttons: 1 }))
    el.focus({ preventScroll: true })
    el.dispatchEvent(new PointerEvent('pointerup', { ...at, pointerId: 1, isPrimary: true, button: 0 }))
    el.dispatchEvent(new MouseEvent('mouseup', { ...at, button: 0 }))
    el.click()
    return { text: `Clicked ${name}.${covered ? ' Something else, such as a dialog, lies over it.' : ''}` }
  }

  if (op === 'type') {
    if (secret(el)) return { error: `${name} is a secret field. Ask the person to fill it in.` }
    const text = a.text ?? ''
    el.focus()
    if (el instanceof HTMLInputElement || el instanceof HTMLTextAreaElement) {
      if (el.readOnly || /^(checkbox|radio|file|submit|button|image|reset)$/.test(el.type)) return { error: `${name} takes no text.` }
      const proto = el instanceof HTMLInputElement ? HTMLInputElement.prototype : HTMLTextAreaElement.prototype
      // Past the setters frameworks put on the element, so that they notice the change.
      Object.getOwnPropertyDescriptor(proto, 'value')!.set!.call(el, a.append ? el.value + text : text)
      el.dispatchEvent(new InputEvent('input', { bubbles: true, composed: true, inputType: 'insertText', data: text }))
      el.dispatchEvent(new Event('change', { bubbles: true }))
    } else if (el.isContentEditable) {
      const s = getSelection()
      s?.selectAllChildren(el)
      if (a.append) s?.collapseToEnd()
      document.execCommand(text ? 'insertText' : 'delete', false, text)
    } else return { error: `${name} takes no text.` }
    if (a.submit) press(el, 'Enter')
    return { text: `Typed into ${name}${a.submit ? ' and pressed Enter' : ''}.` }
  }

  // select
  if (!(el instanceof HTMLSelectElement)) return { error: `${name} is not a select. Click it and pick from what opens.` }
  const want = (a.value ?? '').trim()
  const option = [...el.options].find((o) => o.value === want || o.text.trim() === want) ?? [...el.options].find((o) => o.text.trim().toLowerCase() === want.toLowerCase())
  if (!option) return { error: `${name} has no option ${JSON.stringify(want)}. It has: ${tidy([...el.options].map((o) => o.text.trim()).join(' | '), 600)}` }
  el.value = option.value
  el.dispatchEvent(new Event('input', { bubbles: true }))
  el.dispatchEvent(new Event('change', { bubbles: true }))
  return { text: `Chose ${JSON.stringify(option.text.trim())} in ${name}.` }
}
