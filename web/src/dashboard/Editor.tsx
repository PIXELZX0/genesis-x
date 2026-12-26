/** Arranging the dashboard: blocks are dragged, or moved with their buttons; nothing is kept until Done. */
import { useMutation } from '@tanstack/react-query'
import { ArrowDown, ArrowLeftRight, ArrowUp, GripVertical, LayoutDashboard, LayoutGrid, MessageSquare, Plus, Puzzle, X } from 'lucide-react'
import { Fragment, useEffect, useRef, useState, type DragEvent, type ReactNode } from 'react'
import type { DashboardLayout } from '../api'
import { announce } from '../components/a11y'
import { Page } from '../components/Page'
import { Button, Empty, ErrorText, Modal, PageHeader, cx } from '../components/ui'
import { t } from '../i18n'
import { Block, useBlockList, type BlockInfo } from './blocks'
import { placeAt, placed, same, STANDARD, without, type Column } from './layout'

export function DashboardEditor({ start, onSave, onCancel }: { start: DashboardLayout; onSave: (d: DashboardLayout | null) => Promise<void>; onCancel: () => void }) {
  const [d, setD] = useState(start)
  const [adding, setAdding] = useState(false)
  const [dragged, setDragged] = useState<string | null>(null)
  /** Where it goes when it is let go; `at` counts without it. */
  const [target, setTarget] = useState<{ column: Column; at: number } | null>(null)
  const box = useRef<HTMLDivElement>(null)
  /** The button to go back to once its block has moved. */
  const focus = useRef<{ id: string; act: string } | null>(null)
  const blocks = useBlockList(true)
  // The standard one is stored as none, so that it follows later versions of Genesis X.
  const save = useMutation({ mutationFn: () => onSave(same(d, STANDARD) ? null : d) })
  const info = (id: string): BlockInfo => blocks.find((b) => b.id === id) ?? { id, title: t('dashboard.missing'), about: id, kind: 'plugin' }

  useEffect(() => {
    const f = focus.current
    if (!f) return
    focus.current = null
    const at = [...(box.current?.querySelectorAll<HTMLElement>('[data-block]') ?? [])].find((b) => b.dataset.block === f.id)
    const again = at?.querySelector<HTMLButtonElement>(`[data-act="${f.act}"]:not(:disabled)`) ?? at?.querySelector<HTMLButtonElement>('button:not(:disabled)')
    again?.focus()
  }, [d])

  const move = (id: string, act: string, column: Column, at: number) => {
    focus.current = { id, act }
    setD(placeAt(d, id, column, at))
    announce(t('dashboard.moved', { name: info(id).title, column: t(column === 'main' ? 'dashboard.main' : 'dashboard.side'), n: at + 1 }))
  }

  /** Over a block, the dragged one goes before or after it, by the half the pointer is in. */
  const over = (e: DragEvent<HTMLElement>, column: Column, id: string | null) => {
    if (!dragged) return
    e.preventDefault()
    e.stopPropagation()
    if (id === dragged) return setTarget(null)
    const rest = without(d, dragged)[column]
    let at = rest.length
    if (id) {
      const r = e.currentTarget.getBoundingClientRect()
      at = rest.indexOf(id) + (e.clientY > r.top + r.height / 2 ? 1 : 0)
    }
    if (target?.column !== column || target.at !== at) setTarget({ column, at })
  }

  const drop = (e: DragEvent<HTMLElement>) => {
    e.preventDefault()
    if (dragged && target) setD(placeAt(d, dragged, target.column, target.at))
    setTarget(null)
    setDragged(null)
  }

  const line = <div aria-hidden className="-my-2.5 h-1 shrink-0 rounded-full bg-run" />

  const column = (name: Column) => (
    <section aria-label={t(name === 'main' ? 'dashboard.main' : 'dashboard.side')} className="flex min-h-32 min-w-0 flex-col gap-4 rounded-card pb-10" onDragOver={(e) => over(e, name, null)} onDrop={drop}>
      {d[name].length === 0 && <div className="rounded-card border border-dashed border-line-strong px-4 py-10 text-center text-[13px] text-fg-3">{t('dashboard.dropHere')}</div>}
      {d[name].map((id, i) => {
        const b = info(id)
        const button = (act: string, icon: ReactNode, label: string, onClick: () => void, disabled = false, extra = '') => (
          <button type="button" data-act={act} aria-label={`${b.title}: ${label}`} title={label} disabled={disabled} onClick={onClick} className={cx('hit cursor-pointer text-fg-2 hover:text-fg disabled:cursor-default disabled:opacity-30', extra)}>
            {icon}
          </button>
        )
        const rest = d[name].filter((x) => x !== dragged)
        const before = target?.column === name && id !== dragged && rest[target.at] === id
        const last = target?.column === name && target.at >= rest.length && i === d[name].length - 1
        return (
          <Fragment key={id}>
          {before && line}
          <div
            data-block={id}
            onDragOver={(e) => over(e, name, id)}
            className={cx('overflow-hidden rounded-card border bg-bg', dragged === id ? 'border-run opacity-50' : 'border-line-strong')}
          >
            <div
              draggable
              onDragStart={(e) => {
                e.dataTransfer.effectAllowed = 'move'
                e.dataTransfer.setData('text/plain', b.title)
                setDragged(id)
              }}
              onDragEnd={() => (setDragged(null), setTarget(null))}
              className="flex h-10 cursor-grab items-center gap-3.5 bg-surface px-3 active:cursor-grabbing"
            >
              <GripVertical size={14} aria-hidden className="shrink-0 text-fg-3" />
              <span className="min-w-0 flex-1 truncate text-[13px] font-medium">{b.title}</span>
              {button('up', <ArrowUp size={15} />, t('dashboard.up'), () => move(id, 'up', name, i - 1), i === 0)}
              {button('down', <ArrowDown size={15} />, t('dashboard.down'), () => move(id, 'down', name, i + 1), i === d[name].length - 1)}
              {button('across', <ArrowLeftRight size={15} />, t(name === 'main' ? 'dashboard.toSide' : 'dashboard.toMain'), () => {
                const to = name === 'main' ? 'side' : 'main'
                move(id, 'across', to, Math.min(i, d[to].length))
              })}
              {button('remove', <X size={15} />, t('dashboard.remove'), () => {
                setD(without(d, id))
                announce(t('dashboard.removed', { name: b.title }))
              })}
            </div>
            {/* What it shows, to look at only. */}
            <div inert className="max-h-60 overflow-hidden p-3.5 opacity-60">
              <Block id={id} />
              <p className="text-[12.5px] text-fg-3 [&:not(:only-child)]:hidden">{b.about}</p>
            </div>
          </div>
          {last && line}
          </Fragment>
        )
      })}
    </section>
  )

  return (
    <Page>
      <PageHeader
        title={t('dashboard.edit')}
        subtitle={t('dashboard.editHint')}
        actions={
          <>
            <Button variant="ghost" disabled={same(d, STANDARD)} onClick={() => setD(STANDARD)}>
              {t('dashboard.reset')}
            </Button>
            <Button icon={<Plus size={16} />} onClick={() => setAdding(true)}>
              {t('common.add')}
            </Button>
            <Button onClick={onCancel}>{t('common.cancel')}</Button>
            <Button variant="primary" disabled={save.isPending} onClick={() => save.mutate()}>
              {t('common.done')}
            </Button>
          </>
        }
      />
      <ErrorText error={save.error} />
      <div ref={box} className="mt-6 grid grid-cols-1 gap-6 lg:grid-cols-[minmax(0,1fr)_320px]">
        {column('main')}
        {column('side')}
      </div>
      {d.composer && (
        <div className="flex h-10 items-center gap-3.5 rounded-card border border-line-strong bg-surface px-3">
          <MessageSquare size={14} aria-hidden className="shrink-0 text-fg-3" />
          <span className="min-w-0 flex-1 truncate text-[13px] font-medium">
            {t('dashboard.composer')} <span className="font-normal text-fg-3">· {t('dashboard.composerPlace')}</span>
          </span>
          <button type="button" aria-label={`${t('dashboard.composer')}: ${t('dashboard.remove')}`} title={t('dashboard.remove')} onClick={() => setD({ ...d, composer: false })} className="hit cursor-pointer text-fg-2 hover:text-fg">
            <X size={15} />
          </button>
        </div>
      )}
      {adding && <AddBlock blocks={blocks} d={d} onChange={setD} onClose={() => setAdding(false)} />}
    </Page>
  )
}

function AddBlock({ blocks, d, onChange, onClose }: { blocks: BlockInfo[]; d: DashboardLayout; onChange: (d: DashboardLayout) => void; onClose: () => void }) {
  const on = new Set(placed(d))
  const left = blocks.filter((b) => !on.has(b.id))
  const add = (b: BlockInfo) => {
    // Where it is in the standard dashboard; what is new goes at the side.
    onChange(placeAt(d, b.id, STANDARD.main.includes(b.id) ? 'main' : 'side', Infinity))
    announce(t('dashboard.added', { name: b.title }))
  }
  const row = (key: string, icon: ReactNode, title: string, about: string, onAdd: () => void) => (
    <li key={key} className="flex items-center gap-3 py-2">
      <span aria-hidden className="flex size-8 shrink-0 items-center justify-center rounded-ui border border-line text-fg-2">
        {icon}
      </span>
      <span className="min-w-0 flex-1">
        <span className="block truncate text-[14px]">{title}</span>
        <span className="block truncate text-[12.5px] text-fg-3">{about}</span>
      </span>
      <Button size="sm" icon={<Plus size={13} />} aria-label={`${t('common.add')}: ${title}`} onClick={onAdd}>
        {t('common.add')}
      </Button>
    </li>
  )
  const group = (kind: BlockInfo['kind'], title: string, icon: ReactNode) => {
    const rows = left.filter((b) => b.kind === kind).map((b) => row(b.id, icon, b.title, b.about, () => add(b)))
    if (kind === 'builtin' && !d.composer) rows.push(row('composer', <MessageSquare size={15} />, t('dashboard.composer'), t('dashboard.composerAbout'), () => onChange({ ...d, composer: true })))
    return (
      rows.length > 0 && (
        <section key={kind}>
          <h3 className="label-caps mb-1">{title}</h3>
          <ul>{rows}</ul>
        </section>
      )
    )
  }
  return (
    <Modal title={t('dashboard.addTitle')} subtitle={t('dashboard.addSubtitle')} onClose={onClose} footer={<Button variant="primary" onClick={onClose}>{t('common.done')}</Button>}>
      {left.length === 0 && d.composer && <Empty title={t('dashboard.allAdded')}>{t('dashboard.allAddedBody')}</Empty>}
      {group('builtin', t('dashboard.blocks'), <LayoutGrid size={15} />)}
      {group('widget', t('dashboard.widgets'), <LayoutDashboard size={15} />)}
      {group('plugin', t('nav.plugins'), <Puzzle size={15} />)}
    </Modal>
  )
}
