import { useEffect, useState } from 'react'
import Markdown from 'react-markdown'
import remarkGfm from 'remark-gfm'
import Slugger from 'github-slugger'
import { toString } from 'mdast-util-to-string'
import type { Root } from 'mdast'
import { BookOpen, ArrowLeft, Search, ZoomIn } from 'lucide-react'
import { Dialog } from '../app/ui'

const fontLicense = import.meta.glob<string>('../../node_modules/@fontsource-variable/inter/LICENSE', {
  eager: true,
  query: '?raw',
  import: 'default',
})
const files = import.meta.glob<string>('../../../docs/guide/*.md', {
  eager: true,
  query: '?raw',
  import: 'default',
})
const images = import.meta.glob<string>('../../../docs/guide/images/**/*.{png,webp,jpg,svg}', {
  eager: true,
  query: '?url',
  import: 'default',
})
const articles = Object.entries(files)
  .map(([path, text]) => ({
    id: path.split('/').at(-1)!.slice(0, -3),
    title: /^#\s+(.+)$/m.exec(text)?.[1] ?? path,
    text,
  }))
  .sort((a, b) => Number(b.id === 'start') - Number(a.id === 'start') || a.title.localeCompare(b.title))

// Match the guide checker, including suffixes on repeated headings.
function headingIds() {
  return (tree: Root) => {
    const slugger = new Slugger()
    for (const node of tree.children) {
      if (node.type !== 'heading') continue
      node.data = { ...node.data, hProperties: { id: slugger.slug(toString(node)), tabIndex: -1 } }
    }
  }
}

export default function Help() {
  const [q, setQuery] = useState('')
  const [zoom, setZoom] = useState<{ src: string; alt: string }>()
  const article = articles.find((a) => a.id === location.pathname.split('/')[2])
  useEffect(() => {
    // The browser may attempt its first fragment jump before the guide has loaded.
    if (!article || !location.hash) return
    let target
    try {
      target = document.getElementById(decodeURIComponent(location.hash.slice(1)))
    } catch {
      return
    }
    if (!target?.matches('.guide :is(h1,h2,h3,h4,h5,h6)')) return
    target.scrollIntoView()
    target.focus({ preventScroll: true })
  }, [article])
  return (
    <main className="standalone">
      <div className="toolbar">
        <a href="/" className="inline">
          <ArrowLeft />
          Pages
        </a>
        <span className="divider" />
        <a href="/help" className="inline">
          <BookOpen />
          User guide
        </a>
      </div>
      <div className="scroll">
        <div className="sheet guide">
          {!article && location.pathname.split('/')[2] ? (
            <>
              <h1>Article not found</h1>
              <a href="/help">Browse all articles</a>
            </>
          ) : article ? (
            <>
              <a href="/help" className="inline">
                <ArrowLeft />
                All articles
              </a>
              <Markdown
                remarkPlugins={[remarkGfm, headingIds]}
                components={{
                  a: ({ href, children }) => {
                    const match = /^(?:\.\/)?([a-z0-9_-]+)\.md(#.*)?$/i.exec(href ?? '')
                    if (match) return <a href={'/help/' + match[1] + (match[2] ?? '')}>{children}</a>
                    if (href?.startsWith('#')) return <a href={href}>{children}</a>
                    if (href?.startsWith('https://'))
                      return (
                        <a href={href} rel="noreferrer" target="_blank">
                          {children}
                        </a>
                      )
                    return <>{children}</>
                  },
                  img: ({ src, alt }) => {
                    if (typeof src !== 'string') return null
                    const bundled = images['../../../docs/guide/' + src.replace(/^\.\//, '')]
                    if (!bundled) return null
                    return (
                      <button
                        type="button"
                        className="figure"
                        aria-label={'Enlarge ' + alt}
                        onClick={() => setZoom({ src: bundled, alt: alt ?? 'Screenshot' })}
                      >
                        <img loading="lazy" src={bundled} alt={alt} />
                        <ZoomIn />
                      </button>
                    )
                  },
                }}
              >
                {article.text}
              </Markdown>
            </>
          ) : (
            <>
              <h1>Pages user guide</h1>
              <label className="filter">
                <Search />
                <input
                  type="search"
                  aria-label="Find a task"
                  placeholder="Find a task"
                  value={q}
                  onChange={(e) => setQuery(e.target.value)}
                />
              </label>
              {articles
                .filter((a) => a.text.toLowerCase().includes(q.trim().toLowerCase()))
                .map((a) => (
                  <a className="guide-link" href={'/help/' + a.id} key={a.id}>
                    {a.title}
                  </a>
                ))}
              {q && !articles.some((a) => a.text.toLowerCase().includes(q.trim().toLowerCase())) && (
                <p>No matching articles.</p>
              )}
              <details className="block">
                <summary>Inter font license</summary>
                <pre>{Object.values(fontLicense).join('')}</pre>
              </details>
            </>
          )}
        </div>
      </div>
      {zoom && (
        <Dialog large title={zoom.alt} close={() => setZoom(undefined)}>
          <div className="zoom">
            <img src={zoom.src} alt={zoom.alt} />
          </div>
        </Dialog>
      )}
    </main>
  )
}
