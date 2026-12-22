/** Work a CPU worker does (see cpuPool.ts). */
export type CpuTask =
  | { kind: 'yenc'; data: Uint8Array }
  | { kind: 'hash'; data: Uint8Array; algo: string; format?: 'hex' | 'base64' }
