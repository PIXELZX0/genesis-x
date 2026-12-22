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

/** Markdown with GitHub extensions (tables, task lists, strikethrough) and KaTeX math.
 *  The CJK plugins let `**…)**로` close next to Korean, Chinese or Japanese text, where
 *  plain CommonMark leaves the asterisks showing. */
export const Markdown = memo(function Markdown({ text, className }: { text: string; className?: string }) {
  return (
    <div className={className ? `md ${className}` : 'md'}>
      <ReactMarkdown remarkPlugins={[remarkGfm, remarkCjkFriendly, remarkCjkFriendlyGfmStrikethrough, remarkMath]} rehypePlugins={[[rehypeKatex, { throwOnError: false, strict: false }]]} components={components}>
        {normalizeMath(text)}
      </ReactMarkdown>
    </div>
  )
})
