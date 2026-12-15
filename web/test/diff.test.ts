import test from 'node:test'
import assert from 'node:assert/strict'
import { lineDiff } from '../src/versions/diff.ts'
test('line comparison reports inserted and removed lines with stable numbering', () => {
  const { rows, cut } = lineDiff('Keep\nOld\nKeep', 'Keep\nNew\nKeep\nAnother')
  assert.deepEqual(rows, [
    { kind: 'same', before: 1, after: 1, text: 'Keep' },
    { kind: 'minus', before: 2, text: 'Old' },
    { kind: 'plus', after: 2, text: 'New' },
    { kind: 'same', before: 3, after: 3, text: 'Keep' },
    { kind: 'plus', after: 4, text: 'Another' },
  ])
  assert.equal(cut, false)
})
test('line comparison has bounded work and reports clipping', () => {
  const result = lineDiff('\n'.repeat(100000), 'y'.repeat(100000))
  assert.equal(result.cut, true)
  assert(result.rows.length < 650)
  assert.equal(lineDiff('x', null).rows[0]?.kind, 'minus')
})
