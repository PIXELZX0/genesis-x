import { useQuery, useQueryClient } from '@tanstack/react-query'
import { useEffect } from 'react'
import { api } from './api'
import { openSocket } from './server'
import { useOrg } from './ctx'

/** Chat between people: a direct chat, a group chat or a team's chat. */
export interface RoomMember {
  user_id: string
  name: string
  /** The role on the team, for a team's chat. */
  role: string
}

/** An agent in a group or team chat: it answers when someone mentions it. */
export interface RoomAgent {
  agent_id: string
  name: string
  description: string
  /** Its session for the chat: idle, running, queued, waiting or error. */
  status: string
  session_id: string | null
}

export interface RoomMessage {
  id: number
  user_id: string | null
  user: string | null
  /** Set on an agent's message. */
  agent_id: string | null
  agent: string | null
  /** `notice`: a line from Genesis X itself, its body JSON with a `code` (see noticeText). */
  kind: 'text' | 'notice'
  body: string
  created_at: string
  /** The message in this chat it answers, and how that one starts. */
  reply_to?: { id: number; who: string | null; body: string | null } | null
  /** A copy of a message forwarded from elsewhere; the body is the forwarder's own note. */
  forwarded?: { from: string; text: string; at: string } | null
}

export interface Room {
  id: string
  kind: 'direct' | 'group' | 'team'
  name: string
  /** What the room is called for you: its name, else the other people. */
  title: string
  team_id: string | null
  created_at: string
  members: RoomMember[]
  agents: RoomAgent[]
  unread: number
  last: Pick<RoomMessage, 'body' | 'user_id' | 'user' | 'agent_id' | 'agent' | 'kind' | 'created_at'> | null
}

export interface RoomDetail extends Omit<Room, 'unread' | 'last' | 'created_at'> {
  last_read_id: number
  messages: RoomMessage[]
  has_more: boolean
}

export function useRooms() {
  const { org } = useOrg()
  return useQuery({ queryKey: ['rooms', org.id], queryFn: () => api<Room[]>(`/api/orgs/${org.id}/rooms`), refetchInterval: 60000 })
}

/** Keeps chats live: new messages go into the open room, and the list refreshes. */
export function useRoomEvents() {
  const { org } = useOrg()
  const qc = useQueryClient()
  useEffect(() => {
    let ws: WebSocket | null = null
    let closed = false
    let retry: ReturnType<typeof setTimeout>
    const connect = () => {
      ws = openSocket(`/api/orgs/${org.id}/rooms/events`)
      ws.onmessage = (e) => {
        const ev = JSON.parse(e.data)
        if (ev.type === 'message') {
          qc.setQueryData<RoomDetail>(['room', ev.room_id], (d) => (d && !d.messages.some((m) => m.id === ev.message.id) ? { ...d, messages: [...d.messages, ev.message] } : d))
        } else if (ev.type === 'agent_status') {
          const d = qc.setQueryData<RoomDetail>(['room', ev.room_id], (d) => (d ? { ...d, agents: d.agents.map((a) => (a.agent_id === ev.agent_id ? { ...a, status: ev.status } : a)) } : d))
          // Its first message in the chat made its session.
          if (d?.agents.some((a) => a.agent_id === ev.agent_id && !a.session_id)) qc.invalidateQueries({ queryKey: ['room', ev.room_id] })
          return
        } else if (ev.type === 'room' || ev.type === 'resync') {
          qc.invalidateQueries({ queryKey: ['room'] })
        }
        qc.invalidateQueries({ queryKey: ['rooms', org.id] })
      }
      ws.onclose = () => {
        if (!closed) retry = setTimeout(connect, 3000)
      }
    }
    connect()
    return () => {
      closed = true
      clearTimeout(retry)
      ws?.close()
    }
  }, [org.id, qc])
}
