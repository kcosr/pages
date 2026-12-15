import { useEffect, useState } from 'react'
import { Failure, get, query } from '../app/api'
import { Busy, Dialog, ErrorNotice, bytes, useAction } from '../app/ui'
import { SourceReader, type FullSource } from './Comparison'
import { digest, loadFile, sorted, textual, validate, type Source, type Package } from './files'

type Choice = 'mine' | 'live'
type Row = { path: string; original?: FullSource; mine?: FullSource; live?: FullSource }
type Comparison = { differences: Row[]; identical: FullSource[]; baseHidden: boolean }

async function versionFiles(pageId: string, number: number) {
  const url = query('/pages/' + pageId + '/files', { version_no: number })
  const { files } = await get<Package>(url)
  return files.map((file) => ({ file, url }))
}

async function compare(
  pageId: string,
  base: number | null,
  current: number,
  files: Source[],
  readUrl: string,
): Promise<Comparison> {
  const rows = new Map<string, Row>()
  function add(side: 'original' | Choice, source: FullSource) {
    const path = source.file.path
    const row = rows.get(path) ?? { path }
    row[side] = source
    rows.set(path, row)
  }
  let baseHidden = false
  if (base !== null) {
    try {
      for (const original of await versionFiles(pageId, base)) add('original', original)
    } catch (e) {
      // Withdrawn sources are never available for comparison.
      if (!(e instanceof Failure && e.status === 404)) throw e
      baseHidden = true
    }
  }
  for (const live of await versionFiles(pageId, current)) add('live', live)
  for (const source of files) {
    const file = source.bytes ? { ...source, sha256: await digest(source.bytes) } : source
    add('mine', { file, url: readUrl })
  }
  const differences: Row[] = []
  const identical: FullSource[] = []
  for (const row of rows.values()) {
    if (!row.mine && !row.live) continue
    if (row.mine && row.live && row.mine.file.sha256 === row.live.file.sha256) identical.push(row.live)
    else differences.push(row)
  }
  return { differences, identical, baseHidden }
}

function FileVersion({ label, source, hidden }: { label: string; source?: FullSource; hidden?: boolean }) {
  return (
    <div className="version-source">
      <strong>{label}</strong>
      {source ? (
        <>
          <small>{bytes(source.file.size)} · SHA-256</small>
          <small className="mono">{source.file.sha256}</small>
          {textual(source.file.path) && <SourceReader source={source} label={label + ' · ' + source.file.path} />}
        </>
      ) : (
        <small>{hidden ? 'Unavailable' : 'Absent'}</small>
      )}
    </div>
  )
}

export function Rebase({
  pageId,
  base,
  current,
  files,
  readUrl,
  replace,
  close,
  save,
}: {
  pageId: string
  base: number | null
  current: number
  files: Source[]
  readUrl: string
  replace: boolean
  close: () => void
  save: (files: Source[], current: number) => Promise<void>
}) {
  const [comparison, setComparison] = useState<Comparison>()
  const [error, fail] = useState<unknown>()
  const [choices, choose] = useState<Map<string, Choice>>(new Map())
  const task = useAction()
  useEffect(() => {
    let active = true
    compare(pageId, base, current, files, readUrl).then(
      (result) => {
        if (active) setComparison(result)
      },
      (error) => {
        if (active) fail(error)
      },
    )
    return () => {
      active = false
    }
  }, [pageId, base, current, files, readUrl])

  async function apply() {
    if (!comparison) return
    const included = comparison.identical.slice()
    for (const row of comparison.differences) {
      const side = choices.get(row.path)
      if (!side) throw new Error('Choose a version for each difference.')
      const selected = row[side]
      if (selected) included.push(selected)
    }
    validate(included.map((source) => source.file))
    // Resolve every source from its own immutable URL before replacing the old
    // working copy. A failed read leaves the draft and all choices untouched.
    const resolved: Source[] = []
    for (const { file, url } of included) {
      resolved.push({ ...file, original: file.path, bytes: await loadFile(url, file) })
    }
    await save(sorted(resolved), current)
  }

  return (
    <Dialog title="The active version changed" close={close} locked={task.busy} large>
      <div className="stack">
        <p>
          Choose which files to keep in a private draft based on v{current}.{' '}
          {replace && 'Saving replaces your previous working draft. '}Readers will still see v{current}.
        </p>
        <ErrorNotice error={error} />
        {!comparison && !error && <Busy>Comparing files…</Busy>}
        {comparison && (
          <>
            {comparison.baseHidden && (
              <p className="notice">
                The original version is unavailable. Compare your files with the active version.
              </p>
            )}
            <small>
              {choices.size} of {comparison.differences.length} difference
              {comparison.differences.length === 1 ? '' : 's'} resolved · {comparison.identical.length} identical
            </small>
            {comparison.differences.map((row) => (
              <fieldset className="block file-resolution" key={row.path} disabled={task.busy}>
                <legend>{row.path}</legend>
                <div className="version-options">
                  <FileVersion
                    label={base ? 'Base v' + base : 'No base'}
                    source={row.original}
                    hidden={comparison.baseHidden}
                  />
                  <FileVersion label="Mine" source={row.mine} />
                  <FileVersion label={'Active v' + current} source={row.live} />
                </div>
                <div className="row wrap">
                  {(['mine', 'live'] as const).map((side) => (
                    <label key={side} className="row">
                      <input
                        type="radio"
                        name={'resolve-' + row.path}
                        checked={choices.get(row.path) === side}
                        onChange={() => choose(new Map(choices).set(row.path, side))}
                      />
                      {side === 'mine'
                        ? row.mine
                          ? 'Keep mine'
                          : 'Use mine · remove file'
                        : row.live
                          ? 'Keep active'
                          : 'Use active · remove file'}
                    </label>
                  ))}
                </div>
              </fieldset>
            ))}
          </>
        )}
        <ErrorNotice error={task.error} />
        <div className="actions">
          <button disabled={task.busy} onClick={close}>
            Back to editor
          </button>
          <button
            className="primary"
            disabled={task.busy || choices.size !== comparison?.differences.length}
            onClick={() => task.run(apply)}
          >
            {task.busy ? 'Saving…' : 'Save fresh draft'}
          </button>
        </div>
      </div>
    </Dialog>
  )
}
