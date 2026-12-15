import { useState } from 'react'
import { bytes, ErrorNotice, useAction } from '../app/ui'
import { lineDiff } from './diff'
import { decode, loadFile, type FileMeta, type Source } from './files'

export type Change = FileMeta & {
  change: string
  old_text?: string | null
  new_text?: string | null
  old_sha256?: string | null
  old_size?: number | null
  truncated?: boolean
}
export type FullSource = { url: string; file: Source }

export function SourceReader({ source, label }: { source: FullSource; label: string }) {
  const [text, set] = useState<string>()
  const task = useAction()
  return (
    <div>
      <button
        className="border"
        disabled={task.busy}
        onClick={() =>
          task.run(async () => {
            if (text !== undefined) return set(undefined)
            set(decode(await loadFile(source.url, source.file)))
          })
        }
      >
        {task.busy ? 'Loading…' : text !== undefined ? 'Hide ' + label : 'Read full ' + label}
      </button>
      <ErrorNotice error={task.error} />
      {text !== undefined && (
        <pre tabIndex={0} aria-label={'Full ' + label}>
          {text}
        </pre>
      )}
    </div>
  )
}

export function Changes({
  file,
  before,
  after,
  expanded = false,
  beforeLabel = 'current file',
  afterLabel = 'version file',
}: {
  file: Change
  before?: FullSource
  after?: FullSource
  expanded?: boolean
  beforeLabel?: string
  afterLabel?: string
}) {
  const [open, setOpen] = useState(expanded)
  const available = file.old_text != null || file.new_text != null
  const diff = open && available ? lineDiff(file.old_text, file.new_text) : undefined
  const partial = file.truncated || diff?.cut
  return (
    <details className="file-change" open={open} onToggle={(e) => setOpen(e.currentTarget.open)}>
      <summary>
        <span className="tag">{file.change}</span> {file.path} <small>{bytes(file.size)}</small>
        {file.truncated && <strong> · Partial preview</strong>}
      </summary>
      {open && (
        <div className="stack compact">
          <small>
            {file.media_type} · SHA-256 {file.sha256}
          </small>
          {partial && (
            <p className="notice">
              This comparison is truncated. Check the full source for changes beyond the preview.
            </p>
          )}
          {diff ? (
            <>
              <small>
                − Removed from {beforeLabel} · + Added to {afterLabel}
              </small>
              <pre className="diff" tabIndex={0} aria-label={'Line changes in ' + file.path}>
                {diff.rows.map((line, i) => (
                  <span key={i} className={line.kind}>
                    {String(line.before ?? '').padStart(3)} {String(line.after ?? '').padStart(3)}{' '}
                    {line.kind === 'minus' ? '−' : line.kind === 'plus' ? '+' : ' '} {line.text}
                    {'\n'}
                  </span>
                ))}
              </pre>
            </>
          ) : (
            <small>
              {file.change === 'unchanged' ? 'No changes' : 'Text comparison unavailable for this file.'}
            </small>
          )}
          {partial && before && <SourceReader source={before} label={beforeLabel} />}
          {(partial || !available) && after && <SourceReader source={after} label={afterLabel} />}
        </div>
      )}
    </details>
  )
}
