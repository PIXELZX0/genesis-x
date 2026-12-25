import { useEffect, useState } from 'react'

export interface Written {
  thinking: string
  text: string
}

const NOTHING: Written = { thinking: '', text: '' }

/** Milliseconds between two looks at what is written: words still flow, and the device rests in between. */
const EVERY = 50

/**
 * What the model is writing right now. It comes in pieces, many a second, so it is not part of
 * the conversation's state, which would draw the whole conversation again for every piece: only
 * the end of the transcript follows it (`useWritten`).
 */
export class Writing {
  private now = NOTHING
  private shown = 0
  private due = false
  private follower: ((w: Written) => void) | null = null

  add(piece: Partial<Written>) {
    this.now = { thinking: this.now.thinking + (piece.thinking ?? ''), text: this.now.text + (piece.text ?? '') }
    if (this.due) return
    this.due = true
    // In a frame: a tab nobody looks at draws nothing.
    setTimeout(() => requestAnimationFrame(() => this.show()), Math.max(0, this.shown + EVERY - performance.now()))
  }

  /** Shown at once, together with the message that takes its place. */
  clear() {
    this.now = NOTHING
    this.follower?.(this.now)
  }

  follow(f: (w: Written) => void) {
    this.follower = f
    f(this.now)
    return () => {
      this.follower = null
    }
  }

  private show() {
    this.due = false
    this.shown = performance.now()
    this.follower?.(this.now)
  }
}

export function useWritten(writing?: Writing): Written {
  const [now, setNow] = useState(NOTHING)
  useEffect(() => writing?.follow(setNow), [writing])
  return now
}
