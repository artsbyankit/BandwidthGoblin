import { createHash } from 'node:crypto'
import { Worker } from 'node:worker_threads'
import { WORKERS } from '../cores'
import { decodeYenc, YencError, type YencPart } from '../download/nzb/yenc'
import type { CpuTask } from './cpuTask'
import workerPath from './cpuWorker?modulePath'

/**
 * CPU-heavy work off the main thread, spread over the computer's cores: decoding Usenet
 * articles and checking torrent pieces. Up to WORKERS threads (every core but one), started
 * as the work needs them, so an idle app runs none and a busy one uses every core it has.
 * Small jobs stay on the main thread, where handing them over would cost more than it saves.
 */

interface Job {
  resolve: (value: unknown) => void
  reject: (error: Error) => void
}

interface Slot {
  worker: Worker
  jobs: Map<number, Job>
}

const slots: Slot[] = []
let nextId = 0
/** Set once a worker couldn't start, or after a few died: everything runs inline from then on. */
let broken = false
let deaths = 0
const MAX_DEATHS = 3

/** A worker thread failed or stopped, not the job itself: the caller does the job inline. */
class WorkerLost extends Error {}

function start(): Slot | null {
  try {
    const slot: Slot = { worker: new Worker(workerPath), jobs: new Map() }
    // A script that won't load or a thread that crashes is reported here, not by `new Worker`:
    // its jobs are done inline by their callers, and after a few such deaths no more are started
    const fail = (error: Error): void => {
      const at = slots.indexOf(slot)
      if (at < 0) return
      slots.splice(at, 1)
      if (++deaths >= MAX_DEATHS) broken = true
      const lost = new WorkerLost(error.message)
      for (const job of slot.jobs.values()) job.reject(lost)
      slot.jobs.clear()
      void slot.worker.terminate().catch(() => {})
    }
    slot.worker.on('message', (reply) => {
      const job = slot.jobs.get(reply.id)
      if (!job) return
      slot.jobs.delete(reply.id)
      if (slot.jobs.size === 0) slot.worker.unref()
      if (reply.ok) job.resolve(reply.result)
      else job.reject(reply.yenc ? new YencError(reply.message) : new Error(reply.message))
    })
    slot.worker.on('error', fail)
    slot.worker.on('exit', () => {
      if (slots.includes(slot)) fail(new Error('A worker thread stopped'))
    })
    slots.push(slot)
    return slot
  } catch {
    broken = true
    return null
  }
}

/** The least busy worker, starting another while there are cores left for one. */
function pick(): Slot | null {
  const idle = slots.find((slot) => slot.jobs.size === 0)
  if (idle) return idle
  if (slots.length < WORKERS) return start()
  return slots.reduce((least, slot) => (slot.jobs.size < least.jobs.size ? slot : least))
}

function run<T>(task: CpuTask, transfer: ArrayBuffer[] = []): Promise<T> | null {
  const slot = broken ? null : pick()
  if (!slot) return null
  const id = nextId++
  return new Promise<T>((resolve, reject) => {
    slot.jobs.set(id, { resolve: resolve as (value: unknown) => void, reject })
    slot.worker.ref()
    slot.worker.postMessage({ id, task }, transfer)
  })
}

/** Below these, a job is done inline: quicker than the hand-over. */
const MIN_YENC = 32 * 1024
const MIN_HASH = 64 * 1024

/** decodeYenc, on another core. `body` is copied to the worker, not handed over, so if the
 * worker dies the article is still here to decode inline: a thread fault must never count
 * against the Usenet server. */
export async function decodeYencOffThread(body: Buffer): Promise<YencPart> {
  if (body.byteLength < MIN_YENC) return decodeYenc(body)
  const job = run<YencPart>({ kind: 'yenc', data: body })
  if (!job) return decodeYenc(body)
  let part: YencPart
  try {
    part = await job
  } catch (error) {
    if (error instanceof WorkerLost) return decodeYenc(body)
    throw error
  }
  return {
    ...part,
    data: Buffer.from(part.data.buffer, part.data.byteOffset, part.data.byteLength)
  }
}

/** A hash of `data` (copied, so the caller keeps it), on another core. */
export async function hashOffThread(
  data: Uint8Array,
  algo: string,
  format?: 'hex' | 'base64'
): Promise<string | Uint8Array> {
  const inline = (): string | Uint8Array => {
    const out = createHash(algo).update(data)
    if (format) return out.digest(format)
    const digest = out.digest()
    return new Uint8Array(digest.buffer, digest.byteOffset, digest.byteLength)
  }
  if (data.byteLength < MIN_HASH) return inline()
  const job = run<string | Uint8Array>({ kind: 'hash', data, algo, format })
  if (!job) return inline()
  let result: string | Uint8Array
  try {
    result = await job
  } catch (error) {
    // A worker that died: the piece is still checked, inline. A failure of the hash itself (an
    // unknown algorithm) is the caller's, as it would be inline.
    if (error instanceof WorkerLost) return inline()
    throw error
  }
  return typeof result === 'string'
    ? result
    : new Uint8Array(result.buffer, result.byteOffset, result.byteLength)
}

/** How many worker threads are running now (for tests and diagnostics). */
export const runningWorkers = (): number => slots.length

declare global {
  var __bandwidthGoblinHash: typeof hashOffThread | undefined
}

/** Has torrents check their pieces here, on the worker threads (see patches/uint8-util). */
export function checkTorrentPiecesOffThread(): void {
  globalThis.__bandwidthGoblinHash = hashOffThread
}
