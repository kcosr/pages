// Only the small server preview enters the line matcher. The quadratic table
// has a fixed ceiling even for files consisting entirely of newlines.
const limit = 320
const width = 8192
function sample(value?: string | null) {
  if (!value) return { lines: [], cut: false }
  const lines = value.slice(0, width).split('\n', limit + 1)
  const cut = value.length > width || lines.length > limit
  return { lines: lines.slice(0, limit), cut }
}
export type Line = { kind: 'same' | 'minus' | 'plus'; before?: number; after?: number; text: string }

export function lineDiff(before?: string | null, after?: string | null) {
  const a = sample(before),
    b = sample(after)
  const old = a.lines,
    next = b.lines
  const columns = next.length + 1
  const lcs = new Uint16Array((old.length + 1) * columns)
  for (let i = old.length - 1; i >= 0; i--) {
    for (let j = next.length - 1; j >= 0; j--) {
      const index = i * columns + j
      lcs[index] =
        old[i] === next[j] ? lcs[index + columns + 1]! + 1 : Math.max(lcs[index + columns]!, lcs[index + 1]!)
    }
  }
  const rows: Line[] = []
  let i = 0,
    j = 0
  while (i < old.length || j < next.length) {
    const index = i * columns + j
    if (old[i] === next[j]) {
      rows.push({ kind: 'same', before: i + 1, after: j + 1, text: old[i]! })
      i++
      j++
    } else if (j === next.length || (i < old.length && lcs[index + columns]! >= lcs[index + 1]!)) {
      rows.push({ kind: 'minus', before: i + 1, text: old[i++]! })
    } else rows.push({ kind: 'plus', after: j + 1, text: next[j++]! })
  }
  return { rows, cut: a.cut || b.cut }
}
