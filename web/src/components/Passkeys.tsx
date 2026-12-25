import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { Info, KeyRound, Pencil, Plus, Trash2 } from 'lucide-react'
import { useState } from 'react'
import { api, del, patch } from '../api'
import { clock, ago } from '../format'
import { t } from '../i18n'
import { addPasskey, passkeyBlocker, passkeyError, suggestName, type Passkey } from '../passkey'
import { askConfirm, askText } from './dialogs'
import { Button, Empty, ErrorText, Modal, Tag } from './ui'

/** The signed-in user's passkeys: add one on this device, rename or remove them. */
export function Passkeys({ onClose }: { onClose: () => void }) {
  const qc = useQueryClient()
  const blocker = passkeyBlocker()
  const [error, setError] = useState<unknown>(null)
  const list = useQuery({ queryKey: ['passkeys'], queryFn: () => api<Passkey[]>('/api/auth/passkeys') })
  const refresh = () => qc.invalidateQueries({ queryKey: ['passkeys'] })
  const add = useMutation({
    mutationFn: () => addPasskey(suggestName()),
    onMutate: () => setError(null),
    onSuccess: refresh,
    onError: (e) => setError(passkeyError(e)),
  })
  const rename = useMutation({
    mutationFn: ({ id, name }: { id: string; name: string }) => patch(`/api/auth/passkeys/${id}`, { name }),
    onMutate: () => setError(null),
    onSuccess: refresh,
    onError: setError,
  })
  const remove = useMutation({
    mutationFn: (id: string) => del(`/api/auth/passkeys/${id}`),
    onMutate: () => setError(null),
    onSuccess: refresh,
    onError: setError,
  })
  const host = location.hostname

  return (
    <Modal
      title={t('passkey.title')}
      subtitle={t('passkey.subtitle')}
      onClose={onClose}
      width={560}
      footer={
        <>
          <Button onClick={onClose}>{t('common.close')}</Button>
          {!blocker && (
            <Button variant="primary" icon={<Plus size={15} />} disabled={add.isPending} onClick={() => add.mutate()}>
              {t('passkey.add')}
            </Button>
          )}
        </>
      }
    >
      <div className="overflow-hidden rounded-ui border border-line">
        {list.data?.length === 0 ? (
          <Empty icon={<KeyRound size={24} />} title={t('passkey.none')}>
            {t('passkey.noneBody')}
          </Empty>
        ) : (
          list.data?.map((p, i) => (
            <div key={p.id} className={`flex items-center gap-3 px-4 py-3 ${i ? 'border-t border-line' : ''}`}>
              <span className="flex size-8 shrink-0 items-center justify-center rounded-ui bg-raised">
                <KeyRound size={15} />
              </span>
              <div className="min-w-0 flex-1">
                <div className="flex items-center gap-2">
                  <span className="truncate text-[14px] font-medium">{p.name}</span>
                  <Tag>{p.backed_up ? t('passkey.synced') : t('passkey.deviceOnly')}</Tag>
                </div>
                <p className="truncate font-mono text-[12px] text-fg-3">
                  {p.last_used_at ? t('passkey.meta', { added: clock(p.created_at), used: t('time.ago', { t: ago(p.last_used_at) }) }) : t('passkey.metaNever', { added: clock(p.created_at) })}
                  {p.rp_id !== host && ` · ${p.rp_id}`}
                </p>
              </div>
              <button
                title={t('passkey.rename')}
                className="cursor-pointer text-fg-3 hover:text-fg"
                onClick={async () => {
                  const name = (await askText({ title: t('passkey.rename'), label: t('passkey.renamePrompt'), action: t('common.save'), value: p.name }))?.trim()
                  if (name && name !== p.name) rename.mutate({ id: p.id, name })
                }}
              >
                <Pencil size={15} />
              </button>
              <button title={t('passkey.remove')} className="hit cursor-pointer text-fg-3 hover:text-err" onClick={async () => (await askConfirm(t('passkey.removeConfirm', { name: p.name }), t('passkey.remove'))) && remove.mutate(p.id)}>
                <Trash2 size={15} />
              </button>
            </div>
          ))
        )}
      </div>
      <ErrorText error={error ?? list.error} />
      <p className="flex gap-2 rounded-ui border border-line p-3 text-[12px] leading-relaxed text-fg-3">
        <Info size={14} className="mt-px shrink-0" />
        <span>{blocker ?? t('passkey.note', { host })}</span>
      </p>
    </Modal>
  )
}
