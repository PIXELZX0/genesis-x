import { Globe, FileText, Monitor, Plug, SquareTerminal } from 'lucide-react'

export const TOOL_META: Record<string, { label: string; icon: React.ReactNode; sub: string }> = {
  shell: { label: 'Shell', icon: <SquareTerminal size={15} />, sub: 'bash' },
  files: { label: 'Files', icon: <FileText size={15} />, sub: 'read · edit · grep' },
  browser: { label: 'Browser', icon: <Globe size={15} />, sub: 'Chromium' },
  desktop: { label: 'Desktop', icon: <Monitor size={15} />, sub: 'mouse · keys' },
  mcp: { label: 'MCP', icon: <Plug size={15} />, sub: 'servers' },
}

export function ToolIcons({ tools }: { tools: string[] }) {
  return (
    <span className="flex items-center gap-2 text-fg-2">
      {tools.map((t) => (
        <span key={t} title={TOOL_META[t]?.label ?? t}>
          {TOOL_META[t]?.icon}
        </span>
      ))}
    </span>
  )
}
