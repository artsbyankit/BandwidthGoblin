import type { UpdateState } from '@shared/types'
import { useEffect, useState } from 'react'

/** Whether the update chip shows anything: a download, an install waiting, or a failure. */
export function useUpdateShown(): boolean {
  const { status } = useUpdateState()
  return status === 'downloading' || status === 'ready' || status === 'error'
}

export function useUpdateState(): UpdateState {
  const [update, setUpdate] = useState<UpdateState>({ status: 'idle', autoUpdate: true })
  useEffect(() => {
    const stop = window.plexo.onUpdateState(setUpdate)
    window.plexo.updateState().then(setUpdate, () => {})
    return stop
  }, [])
  return update
}
