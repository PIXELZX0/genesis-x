import { AppWindow, Brain, Database, Globe, FileText, Lock, Mail, Monitor, Plug, Shapes, Smartphone, SquareTerminal } from 'lucide-react'
import { t } from '../i18n'

const meta = (label: () => string, icon: React.ReactNode, sub: () => string) => ({
  get label() {
    return label()
  },
  icon,
  get sub() {
    return sub()
  },
})

export const TOOL_META: Record<string, { label: string; icon: React.ReactNode; sub: string }> = {
  shell: meta(() => t('tools.shell'), <SquareTerminal size={15} />, () => 'bash'),
  files: meta(() => t('tools.files'), <FileText size={15} />, () => t('tools.files.sub')),
  browser: meta(() => t('tools.browser'), <Globe size={15} />, () => 'Firefox'),
  desktop: meta(() => t('tools.desktop'), <Monitor size={15} />, () => t('tools.desktop.sub')),
  mcp: meta(() => t('tools.mcp'), <Plug size={15} />, () => t('tools.mcp.sub')),
  memory: meta(() => t('tools.memory'), <Brain size={15} />, () => t('tools.memory.sub')),
  email: meta(() => t('tools.email'), <Mail size={15} />, () => 'send_email · read_email'),
  vault: meta(() => t('tools.vault'), <Lock size={15} />, () => t('tools.vault.sub')),
  storage: meta(() => t('tools.storage'), <Database size={15} />, () => 's3'),
  device: meta(() => t('tools.device'), <Smartphone size={15} />, () => t('tools.device.sub')),
  user_browser: meta(() => t('tools.user_browser'), <AppWindow size={15} />, () => t('tools.user_browser.sub')),
  artifacts: meta(() => t('tools.artifacts'), <Shapes size={15} />, () => t('tools.artifacts.sub')),
}

export function ToolIcons({ tools }: { tools: string[] }) {
  return (
    <span className="flex items-center gap-2 text-fg-2">
      {tools.map((t) => (
        <span key={t} title={TOOL_META[t]?.label ?? t}>
          <span aria-hidden>{TOOL_META[t]?.icon}</span>
          <span className="sr-only">{TOOL_META[t]?.label ?? t}</span>
        </span>
      ))}
    </span>
  )
}
