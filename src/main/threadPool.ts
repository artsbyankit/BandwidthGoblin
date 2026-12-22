import { CORES } from './cores'

// Imported first, before anything uses it: libuv's thread pool (disk writes and reads, file
// hashing, DNS) reads its size once, on first use. Node's default is 4 whatever the computer
// has; one per core lets dozens of streams write at once without queuing behind 4 threads.
// Left alone when it was set from outside.
if (!process.env.UV_THREADPOOL_SIZE) {
  process.env.UV_THREADPOOL_SIZE = String(Math.min(1024, Math.max(4, CORES)))
}
