import { apart } from '../apart'

// xterm.js and noVNC come with these: half a megabyte that only an open computer needs.
const loading = () => <div className="h-full w-full bg-[#050505]" />

export const TerminalView = apart(() => import('./TerminalView').then((m) => m.TerminalView), loading)
export const VncView = apart(() => import('./VncView').then((m) => m.VncView), loading)
