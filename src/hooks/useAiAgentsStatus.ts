import { useCallback, useEffect, useRef, useState, type MutableRefObject } from 'react'
import { invoke } from '@tauri-apps/api/core'
import { isTauri, mockInvoke } from '../mock-tauri'
import {
  createCheckingAiAgentsStatus,
  createMissingAiAgentsStatus,
  normalizeAiAgentsStatus,
  type AiAgentId,
  type AiAgentsStatus,
} from '../lib/aiAgents'

type RawAiAgentsStatus = Partial<Record<AiAgentId, { installed?: boolean | null; version?: string | null }>>

export const AI_AGENTS_STATUS_PROBE_TIMEOUT_MS = 5000

interface UseAiAgentsStatusOptions {
  /**
   * When false, the hook stays in its initial state and never calls the
   * Tauri probe. Used to skip the ~1 s discovery cost when AI features are
   * disabled or in lightweight window routes that never render agent-aware UI.
   *
   * Defaults to true to preserve existing behaviour for callers that pass
   * no options.
   */
  enabled?: boolean
}

export interface UseAiAgentsStatusResult {
  statuses: AiAgentsStatus
  refresh: () => void
}

type IdleHandle =
  | { kind: 'idle'; id: number }
  | { kind: 'timeout'; id: ReturnType<typeof setTimeout> }

interface ProbeSession {
  cancelled: boolean
  timeoutId: ReturnType<typeof setTimeout> | null
  idleHandle: IdleHandle | null
}

function tauriCall<T>(command: string): Promise<T> {
  return isTauri() ? invoke<T>(command) : mockInvoke<T>(command)
}

function scheduleIdle(callback: () => void): IdleHandle {
  const requestIdle = (typeof window !== 'undefined' ? window.requestIdleCallback?.bind(window) : undefined)
  if (typeof requestIdle === 'function') {
    return { kind: 'idle', id: requestIdle(callback) }
  }
  return { kind: 'timeout', id: setTimeout(callback, 0) }
}

function cancelIdle(handle: IdleHandle): void {
  if (handle.kind === 'idle') {
    const cancelIdleFn = (typeof window !== 'undefined' ? window.cancelIdleCallback?.bind(window) : undefined)
    if (typeof cancelIdleFn === 'function') {
      cancelIdleFn(handle.id)
    }
    return
  }

  clearTimeout(handle.id)
}

function cancelProbeSession(session: ProbeSession | null): void {
  if (!session) return
  session.cancelled = true
  if (session.timeoutId !== null) {
    clearTimeout(session.timeoutId)
    session.timeoutId = null
  }
  if (session.idleHandle !== null) {
    cancelIdle(session.idleHandle)
    session.idleHandle = null
  }
}

function scheduleAgentStatusProbe(
  probeSessionRef: MutableRefObject<ProbeSession | null>,
  applyStatuses: (status: AiAgentsStatus) => void,
  defer: boolean,
): void {
  cancelProbeSession(probeSessionRef.current)

  const session: ProbeSession = {
    cancelled: false,
    timeoutId: null,
    idleHandle: null,
  }
  probeSessionRef.current = session

  const clearProbeTimeout = () => {
    if (session.timeoutId === null) return
    clearTimeout(session.timeoutId)
    session.timeoutId = null
  }

  const fire = () => {
    if (session.cancelled) return

    session.timeoutId = setTimeout(() => {
      if (!session.cancelled) {
        applyStatuses(createMissingAiAgentsStatus())
      }
    }, AI_AGENTS_STATUS_PROBE_TIMEOUT_MS)

    tauriCall<RawAiAgentsStatus>('get_ai_agents_status')
      .then((result) => {
        clearProbeTimeout()
        if (!session.cancelled) {
          applyStatuses(normalizeAiAgentsStatus(result))
        }
      })
      .catch(() => {
        clearProbeTimeout()
        if (!session.cancelled) {
          applyStatuses(createMissingAiAgentsStatus())
        }
      })
  }

  if (defer) {
    session.idleHandle = scheduleIdle(fire)
  } else {
    fire()
  }
}

export function useAiAgentsStatus(options?: UseAiAgentsStatusOptions): UseAiAgentsStatusResult {
  const enabled = options?.enabled ?? true
  const [statuses, setStatuses] = useState<AiAgentsStatus>(createCheckingAiAgentsStatus())
  const probeSessionRef = useRef<ProbeSession | null>(null)

  const scheduleProbe = useCallback((defer: boolean) => {
    if (!enabled) return
    scheduleAgentStatusProbe(probeSessionRef, setStatuses, defer)
  }, [enabled])

  useEffect(() => {
    if (!enabled) {
      // Skip the probe entirely. Status is intentionally NOT reset — last-known
      // results stay in memory across enabled/disabled toggles so that a brief
      // disable does not blank out the badge.
      return
    }

    scheduleProbe(true)
    return () => {
      cancelProbeSession(probeSessionRef.current)
      probeSessionRef.current = null
    }
  }, [enabled, scheduleProbe])

  const refresh = useCallback(() => {
    setStatuses(createCheckingAiAgentsStatus())
    scheduleProbe(false)
  }, [scheduleProbe])

  return { statuses, refresh }
}
