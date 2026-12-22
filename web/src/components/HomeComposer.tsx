import { useMutation, useQueryClient } from '@tanstack/react-query'
import { ChevronDown } from 'lucide-react'
import { useRef, useState } from 'react'
import { useNavigate } from 'react-router-dom'
import { post, type Agent } from '../api'
import { useOrg } from '../ctx'
import { locale, t } from '../i18n'
import { Character } from './Character'
import { DictationStatus, MicButton, joinText, useDictation } from './Dictation'
import { MessageText, SendButton, messageBox, sends } from './MessageBox'
import { ErrorText, cx } from './ui'

const LAST = 'gx.home.agent'

/** Give an agent something to do without opening its chat first. */
export function HomeComposer({ agents }: { agents: Agent[] }) {
  const { org } = useOrg()
  const nav = useNavigate()
  const qc = useQueryClient()
  const [text, setText] = useState('')
  const [picked, setPicked] = useState(() => localStorage.getItem(LAST))
  const box = useRef<HTMLTextAreaElement>(null)
  const dictation = useDictation(org.id, (said) => setText((cur) => joinText(cur, said)))
  const agent = agents.find((a) => a.id === picked) ?? agents[0]
  const send = useMutation({
    mutationFn: async () => {
      const chat = await post<{ id: string }>(`/api/agents/${agent.id}/chat`)
      const r = await post<{ session?: string }>(`/api/sessions/${chat.id}/messages`, { text, images: [], attachments: [], interrupt: false, lang: locale() })
      return r.session ?? chat.id
    },
    onSuccess: (id) => {
      qc.invalidateQueries({ queryKey: ['sessions-org'] })
      qc.invalidateQueries({ queryKey: ['overview'] })
      nav(`/chat/${id}`)
    },
  })
  const ready = !!text.trim() && !send.isPending
  const submit = () => ready && send.mutate()
  return (
    <form
      className="shrink-0 px-3 pb-2 md:px-8 md:pb-5"
      onSubmit={(e) => {
        e.preventDefault()
        submit()
      }}
    >
      <div className={cx('mx-auto max-w-[760px]', messageBox)}>
        <MessageText
          box={box}
          value={text}
          onChange={(e) => setText(e.target.value)}
          onKeyDown={(e) => {
            if (!sends(e)) return
            e.preventDefault()
            submit()
          }}
          aria-label={t('home.taskFor', { name: agent.name })}
          placeholder={t('home.taskPlaceholder')}
          className="px-4 pt-3.5"
        />
        <DictationStatus d={dictation} />
        <div className="flex items-center gap-1 p-1.5">
          {/* The phone's own picker, drawn as the agent it has picked. */}
          <label className="relative flex h-9 min-w-0 items-center gap-1.5 rounded-full pr-2.5 pl-1.5 text-[13px] text-fg-2 hover:bg-raised focus-within:outline-2 focus-within:outline-ink pointer-coarse:h-11">
            <Character character={agent.character} color={agent.character_color} size={26} />
            <span aria-hidden className="truncate">
              {agent.name}
            </span>
            <ChevronDown size={14} aria-hidden className="shrink-0" />
            <select
              aria-label={t('home.agent')}
              value={agent.id}
              onChange={(e) => {
                localStorage.setItem(LAST, e.target.value)
                setPicked(e.target.value)
              }}
              className="absolute inset-0 size-full cursor-pointer opacity-0"
            >
              {agents.map((a) => (
                <option key={a.id} value={a.id} className="bg-surface">
                  {a.name}
                </option>
              ))}
            </select>
          </label>
          <span className="flex-1" />
          <MicButton d={dictation} />
          <SendButton label={t('chat.send')} disabled={!ready} />
        </div>
      </div>
      {(send.error || dictation.error) && (
        <div className="mx-auto mt-2 max-w-[760px]">
          <ErrorText error={send.error ?? dictation.error} />
        </div>
      )}
    </form>
  )
}
