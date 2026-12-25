import { memo } from 'react'
import ReactMarkdown, { type Components } from 'react-markdown'
import remarkCjkFriendly from 'remark-cjk-friendly'
import remarkCjkFriendlyGfmStrikethrough from 'remark-cjk-friendly-gfm-strikethrough'
import remarkGfm from 'remark-gfm'
import remarkMath from 'remark-math'
import rehypeKatex from 'rehype-katex'
import 'katex/dist/katex.min.css'

// Models often write LaTeX as \( … \) and \[ … \]; remark-math reads $ … $ and $$ … $$.
// Code spans and fenced blocks are left alone.
const CODE = /(```[\s\S]*?(?:```|$)|~~~[\s\S]*?(?:~~~|$)|`[^`\n]*`)/g
export function normalizeMath(src: string): string {
  return src
    .split(CODE)
    .map((part, i) =>
      i % 2
        ? part
        : part
            .replace(/\\\[([\s\S]+?)\\\]/g, (_, m: string) => `\n$$\n${m.trim()}\n$$\n`)
            .replace(/\\\(([\s\S]+?)\\\)/g, (_, m: string) => `$${m.trim()}$`)
            // Amounts like $5, $1,200.50 or $3k are money, not the start of math.
            .replace(/(^|[^\\$])\$(?=\d[\d,]*(?:\.\d+)?(?:[kKmMbB])?(?:$|[\s.,;:!?)%/-]))/gm, '$1\\$'),
    )
    .join('')
}

const components: Components = {
  a: ({ node: _node, ...p }) => <a {...p} target="_blank" rel="noopener noreferrer" />,
  pre: ({ node: _node, ...p }) => <pre {...p} tabIndex={0} />,
  table: ({ node: _node, ...p }) => (
    <div className="md-table" tabIndex={0}>
      <table {...p} />
    </div>
  ),
}

/**
 * A text cut where its parts read the same alone as together: before a paragraph or a heading
 * after an empty line, outside code and math. Texts with something that reaches further (raw
 * HTML, link and footnote definitions) stay whole.
 */
export function parts(text: string): string[] {
  if (/^ {0,3}(<(pre|script|style|textarea|[!?])|\[[^\]\n]+\]:)/im.test(text)) return [text]
  const out: string[] = []
  let from = 0
  let at = 0
  let empty = false
  // What ends the code or math the line is in.
  let until: RegExp | null = null
  for (const line of text.split('\n')) {
    if (until) {
      if (until.test(line)) until = null
    } else {
      const fence = /^\s*(?:[-*+>]\s+|\d+[.)]\s+)*(`{3,}|~{3,}|\$\$)/.exec(line)?.[1]
      if (empty && /^(#{1,6} |\*\*[^\s*]|\p{L})/u.test(line)) {
        out.push(text.slice(from, at))
        from = at
      }
      if (fence === '$$') until = /^\s*\$\$|\$\$\s*$/.test(line.trim().slice(2)) ? null : /\$\$\s*$/
      else if (fence) until = new RegExp(`^[\\s>]*${fence[0]}{${fence.length},}\\s*$`)
      else if (line.lastIndexOf('\\[') > line.lastIndexOf('\\]')) until = /\\\]/
    }
    empty = !line.trim()
    at += line.length + 1
  }
  out.push(text.slice(from))
  return out
}

const Body = memo(function Body({ text }: { text: string }) {
  return (
    <ReactMarkdown remarkPlugins={[remarkGfm, remarkCjkFriendly, remarkCjkFriendlyGfmStrikethrough, remarkMath]} rehypePlugins={[[rehypeKatex, { throwOnError: false, strict: false }]]} components={components}>
      {normalizeMath(text)}
    </ReactMarkdown>
  )
})

/** Markdown with GitHub extensions (tables, task lists, strikethrough) and KaTeX math.
 *  The CJK plugins let `**…)**로` close next to Korean, Chinese or Japanese text, where
 *  plain CommonMark leaves the asterisks showing.
 *
 *  A `growing` text, an answer being written, is read in parts, so that a word more takes
 *  reading only the last one again. */
export const Markdown = memo(function Markdown({ text, growing }: { text: string; growing?: boolean }) {
  return <div className="md">{growing ? parts(text).map((p, i) => <Body key={i} text={p} />) : <Body text={text} />}</div>
})
