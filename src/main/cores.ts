import { availableParallelism } from 'node:os'

/** How many cores this computer has: read when the app starts, never fixed, so a 4-core laptop
 * and a 32-core workstation each use what they have. */
export const CORES = Math.max(1, availableParallelism())

/** Threads for heavy work (see workers/cpuPool.ts): every core but one, which stays with the
 * app's own main thread so downloads keep being handed out and the window stays smooth. */
export const WORKERS = Math.max(1, CORES - 1)
