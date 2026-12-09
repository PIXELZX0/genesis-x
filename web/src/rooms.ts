import { useQuery, useQueryClient } from '@tanstack/react-query'
import { useEffect } from 'react'
import { api, wsUrl } from './api'
import { useOrg } from './ctx'

/** Chat between people: a direct chat, a group chat or a team's chat. */
export interface RoomMember {
  user_id: string
  name: string
  /** The role on the team, for a team's chat. */
  role: string
}

export interface RoomMessage {
  id: number
  user_id: string | null
  user: string | null
  body: string
  created_at: string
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
  unread: number
  last: { body: string; user_id: string | null; user: string | null; created_at: string } | null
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
      ws = new WebSocket(wsUrl(`/api/orgs/${org.id}/rooms/events`))
      ws.onmessage = (e) => {
        const ev = JSON.parse(e.data)
        if (ev.type === 'message') {
          qc.setQueryData<RoomDetail>(['room', ev.room_id], (d) => (d && !d.messages.some((m) => m.id === ev.message.id) ? { ...d, messages: [...d.messages, ev.message] } : d))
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
