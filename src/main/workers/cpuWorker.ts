import { createHash } from 'node:crypto'
import { parentPort } from 'node:worker_threads'
import { decodeYenc, YencError } from '../download/nzb/yenc'
import type { CpuTask } from './cpuTask'

/** A buffer of its own, whole: what can be handed back to the main thread without a copy. */
function owned(data: Buffer): Buffer {
  return data.byteOffset === 0 && data.byteLength === data.buffer.byteLength
    ? data
    : Buffer.from(data)
}

const port = parentPort!
port.on('message', ({ id, task }: { id: number; task: CpuTask }) => {
  try {
    const input = Buffer.from(task.data.buffer, task.data.byteOffset, task.data.byteLength)
    if (task.kind === 'yenc') {
      const part = decodeYenc(input)
      const data = owned(part.data)
      port.postMessage({ id, ok: true, result: { ...part, data } }, [data.buffer as ArrayBuffer])
    } else {
      const out = createHash(task.algo).update(input)
      port.postMessage({
        id,
        ok: true,
        result: task.format ? out.digest(task.format) : out.digest()
      })
    }
  } catch (error) {
    port.postMessage({
      id,
      ok: false,
      yenc: error instanceof YencError,
      message: error instanceof Error ? error.message : String(error)
    })
  }
})
