/**
 * Panel translations. `en` is the source of truth: its keys type every lookup, and
 * other languages must translate every key. The language lives in a module variable,
 * so plain functions (formatters, provider metadata) can call `t` too; switching
 * remounts the tree under the provider so everything re-renders in the new language.
 */
import { createContext, Fragment, useContext, useState, type ReactNode } from 'react'
import { en, type Key } from './en'
import { ko } from './ko'

export type Lang = 'en' | 'ko'
export type { Key }

export const LANGS: { id: Lang; label: string }[] = [
  { id: 'en', label: 'EN' },
  { id: 'ko', label: '한국어' },
]

const DICTS: Record<Lang, Record<Key, string>> = { en, ko }
const STORAGE = 'gx.lang'

function detect(): Lang {
  const saved = localStorage.getItem(STORAGE)
  if (saved === 'en' || saved === 'ko') return saved
  return navigator.language?.toLowerCase().startsWith('ko') ? 'ko' : 'en'
}

let current: Lang = detect()
document.documentElement.lang = current

/** BCP 47 locale for Intl and toLocale* formatting. */
export const locale = () => (current === 'ko' ? 'ko-KR' : 'en-US')

type Vars = Record<string, string | number>

function fill(s: string, vars?: Vars) {
  return vars ? s.replace(/\{(\w+)\}/g, (m, k: string) => (k in vars ? String(vars[k]) : m)) : s
}

export function t(key: Key, vars?: Vars): string {
  return fill(DICTS[current][key] ?? en[key] ?? key, vars)
}

/** Translate a value known only at runtime (a status from the server); unknown values show as is. */
/** Whether there are words for a key made at run time, like a tool's name. */
export const known = (key: string): key is Key => key in en

export function tr(prefix: string, value: string, vars?: Vars): string {
  const k = `${prefix}.${value}`
  const s = (DICTS[current] as Record<string, string>)[k] ?? (en as Record<string, string>)[k]
  return s ? fill(s, vars) : value
}

const C = createContext<{ lang: Lang; setLang: (l: Lang) => void }>({ lang: current, setLang: () => {} })

export function I18nProvider({ children }: { children: ReactNode }) {
  const [lang, setState] = useState(current)
  const setLang = (l: Lang) => {
    localStorage.setItem(STORAGE, l)
    current = l
    document.documentElement.lang = l
    setState(l)
  }
  return (
    <C.Provider value={{ lang, setLang }}>
      <Fragment key={lang}>{children}</Fragment>
    </C.Provider>
  )
}

export const useLang = () => useContext(C)
