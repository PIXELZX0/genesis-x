import { memo } from 'react'
import { apart } from '../apart'

/** The renderer and KaTeX load in their own chunk; replies show as plain text until it arrives. */
export const MarkdownFile = apart(() => import('./Markdown').then((m) => m.Markdown), ({ text }) => <p className="text-[14px] leading-relaxed break-words whitespace-pre-wrap">{text}</p>)

export const Markdown = memo(MarkdownFile)
