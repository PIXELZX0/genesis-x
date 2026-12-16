import { Suspense, lazy } from 'react'

// The renderer and KaTeX load in their own chunk; replies show as plain text until it arrives.
const MarkdownBody = lazy(() => import('./Markdown').then((m) => ({ default: m.Markdown })))

export function Markdown({ text }: { text: string }) {
  return (
    <Suspense fallback={<p className="text-[14px] leading-relaxed break-words whitespace-pre-wrap">{text}</p>}>
      <MarkdownBody text={text} />
    </Suspense>
  )
}
