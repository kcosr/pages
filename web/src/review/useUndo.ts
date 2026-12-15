import { useState } from 'react'

type Snapshot = { path: string; bytes: Uint8Array<ArrayBuffer> }
type Stack = { undo: Snapshot[]; redo: Snapshot[] }

// Share a memory budget across the package. No draft bytes leave the tab.
function append(entries: Snapshot[], current: Snapshot) {
  const next = [...entries, current]
  let size = 0
  for (let i = next.length - 1; i >= 0; i--) {
    size += next[i]!.bytes.byteLength
    if (i < next.length - 1 && (next.length - i > 100 || size > 32 * 1024 * 1024)) return next.slice(i + 1)
  }
  return next
}

export function useUndo(path: string, bytes?: Uint8Array<ArrayBuffer>) {
  const [history, set] = useState<Stack>({ undo: [], redo: [] })
  function replay(action: keyof Stack) {
    if (!bytes) return
    const list = history[action]
    const at = list.findLastIndex((f) => f.path === path)
    if (at < 0) return
    const reverse = action === 'undo' ? 'redo' : 'undo'
    set({
      ...history,
      [action]: list.toSpliced(at, 1),
      [reverse]: append(history[reverse], { path, bytes }),
    })
    return list[at]!.bytes
  }
  function record() {
    if (bytes)
      set({ undo: append(history.undo, { path, bytes }), redo: history.redo.filter((f) => f.path !== path) })
  }
  function forget(names: string[]) {
    const keep = (f: Snapshot) => !names.includes(f.path)
    set({ undo: history.undo.filter(keep), redo: history.redo.filter(keep) })
  }
  function rename(next: string) {
    const move = (f: Snapshot) => (f.path === path ? { ...f, path: next } : f)
    set({ undo: history.undo.map(move), redo: history.redo.map(move) })
  }
  return {
    canUndo: history.undo.some((f) => f.path === path),
    canRedo: history.redo.some((f) => f.path === path),
    reset: () => set({ undo: [], redo: [] }),
    replay,
    record,
    forget,
    rename,
  }
}
