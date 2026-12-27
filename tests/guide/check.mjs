import assert from 'node:assert/strict'
import { readdirSync, readFileSync, realpathSync } from 'node:fs'
import { relative, resolve, sep } from 'node:path'
import { fileURLToPath, pathToFileURL } from 'node:url'
import { articleFigures, calloutCount, inspectPng, plain, readDocument, requireWeb, root } from './figures.mjs'
import { tasks, team } from './tasks.mjs'

const Slugger = requireWeb('github-slugger').default
const ts = requireWeb('typescript')
const articles = Object.keys(tasks)
const guide = 'docs/guide/'
const projectPath = (path) => relative(root, path).split(sep).join('/')
const files = (dir) =>
  readdirSync(resolve(root, dir), { recursive: true, withFileTypes: true })
    .filter((entry) => !entry.isDirectory())
    .map((entry) => projectPath(resolve(entry.parentPath, entry.name)))
const docs = [
  'README.md',
  'DESIGN.md',
  'CHANGELOG.md',
  'SECURITY.md',
  ...files('docs')
    .concat(files('design'))
    .filter((file) => file.endsWith('.md')),
]
const source = new Map()
const referenced = new Set()
const routes = new Set()
const examples = new Set()
const titles = new Set()

// Read the same GFM syntax as bundled Help, without treating code samples as
// links. GitHub adds numeric suffixes to repeated heading IDs.
for (const file of docs) {
  const doc = readDocument(file)
  const slugger = new Slugger()
  const headings = doc.children.filter((node) => node.type === 'heading')
  const anchors = new Set(headings.map((h) => slugger.slug(plain(h))))
  source.set(file, { doc, anchors, headings })
}

function checkArticle(id) {
  const file = guide + id + '.md'
  const { doc, headings } = source.get(file)
  assert(/^[a-z][a-z0-9_-]*$/.test(id) && id !== 'journey', 'Invalid article ID ' + id)
  assert(
    doc.children[0] === headings[0] &&
      headings[0].depth === 1 &&
      headings.filter((h) => h.depth === 1).length === 1,
    'Expected one leading heading in ' + file,
  )
  let depth = 0
  for (const h of headings) {
    assert(plain(h).trim() && h.depth <= depth + 1, 'Empty or skipped heading in ' + file)
    depth = h.depth
  }
  const title = plain(headings[0]).trim()
  assert(!titles.has(title), 'Duplicate guide title ' + title)
  titles.add(title)
  const body = plain(doc, { includeImageAlt: false }).toLowerCase().replace(/\s+/g, ' ')
  for (const term of tasks[id]) assert(body.includes(term.toLowerCase()), file + ' is missing the action ' + term)
  assert(/\b(?:keyboard|tab|escape|enter)\b/.test(body), 'Missing keyboard guidance in ' + file)
  if (id !== 'start') assert(/\b(?:phone|mobile|touch|narrow)\b/.test(body), 'Missing mobile guidance in ' + file)
  const expected = articleFigures(id, doc)
  const targets = checkSteps(id, expected)
  for (const [name, { count, path }] of expected) {
    const image = inspectPng(readFileSync(path), name)
    const found = calloutCount(image, name)
    if (count) assert.equal(found, count, 'Marker count differs from caption for ' + name)
    if (targets.get(name) !== undefined)
      assert.equal(found, targets.get(name), 'Marker count differs from browser steps for ' + name)
    referenced.add(projectPath(path))
  }
}

// The chapter helpers shot() and picture() prepend the article ID. Check their
// call sites as well as direct figure() calls. The dry run independently checks
// the targets and names that actually execute, including in conditional flows.
function checkSteps(id, expected) {
  const file = resolve(root, 'tests/guide', (id === 'start' ? 'capture' : id) + '.mjs')
  const script = ts.createSourceFile(
    file,
    readFileSync(file, 'utf8'),
    ts.ScriptTarget.Latest,
    false,
    ts.ScriptKind.JS,
  )
  const steps = new Map()
  function visit(node) {
    if (
      ts.isCallExpression(node) &&
      ts.isIdentifier(node.expression) &&
      ['figure', 'shot', 'picture'].includes(node.expression.text)
    ) {
      const direct = node.expression.text === 'figure'
      const args = node.arguments
      const label = args[direct ? 1 : 0]
      if (label && ts.isStringLiteralLike(label)) {
        const name = direct ? label.text : id + '/' + label.text
        assert(expected.has(name) && !steps.has(name), 'Unreferenced or duplicate browser step ' + name)
        const targets = direct ? args[2]?.elements : args.slice(1)
        steps.set(name, targets && !targets.some(ts.isSpreadElement) ? targets.length : undefined)
      }
    }
    ts.forEachChild(node, visit)
  }
  visit(script)
  for (const name of expected.keys()) assert(steps.has(name), 'Missing browser step for ' + name)
  return steps
}

function checkLink(file, url, image) {
  assert(url && !/[\u0000-\u001f\\]/.test(url), 'Invalid link in ' + file)
  const target = new URL(url, pathToFileURL(resolve(root, file)))
  assert(!target.username && !target.password, 'Credentials in a URL in ' + file)
  if (target.protocol !== 'file:') {
    assert(
      !image &&
        (url.startsWith('https://') ||
          (!file.startsWith(guide) && /^http:\/\/(?:localhost|127\.0\.0\.1)(?::\d+)?(?:\/|$)/.test(url))),
      'Unsupported or unbundled URL in ' + file,
    )
    return
  }
  assert(!target.search && !target.host && !/^(?:file:|\/)/i.test(url), 'Use a relative link in ' + file)
  const path = fileURLToPath(target)
  const dest = projectPath(path)
  assert(!dest.startsWith('../') && dest !== '..', 'Link escapes the checkout in ' + file)
  assert(realpathSync(path) === resolve(path), 'Unexpected symlink in ' + file + ' to ' + url)
  if (target.hash) {
    const heading = decodeURIComponent(target.hash.slice(1))
    assert(source.get(dest)?.anchors.has(heading), 'Unknown heading in ' + file + ' → ' + url)
  }
  if (file.startsWith(guide)) {
    if (image) assert(referenced.has(dest), 'Image without a caption or outside the guide in ' + file)
    else {
      const match = /^(?:\.\/)?([a-z0-9_-]+)\.md(?:#.*)?$/.exec(url)
      assert(match && Object.hasOwn(tasks, match[1]), 'Link unavailable in bundled Help in ' + file + ' → ' + url)
      if (file === guide + 'start.md') routes.add(match[1])
    }
  } else if (image) inspectPng(readFileSync(path), dest)
  return dest
}

// Check the documented Pages commands statically. Never execute shell snippets,
// substitute environment variables or connect to a configured installation.
const agentCommands = {
  login: 'scope no-browser',
  logout: '',
  projects: 'limit cursor',
  list: 'limit cursor project parent folder shared',
  search: 'limit cursor project folder kind include-text',
  get: 'page',
  'list-versions': 'page limit cursor',
  files: 'page version path offset limit',
  'folder create': 'project parent folder name operation-id',
  'create-page': 'project parent folder name message operation-id',
  'create-version': 'page expected-active-version message operation-id',
  'activate-version': 'page version expected-activation operation-id',
  status: 'submission',
  receipt: 'operation',
}
const operatorCommands = {
  serve: '',
  contracts: '',
  'config check': '',
  'db migrate': '',
  'db verify': '',
  'admin bootstrap': 'login name password-file',
  'admin enable-multi-user': 'confirm',
  'admin reset-owner-password': 'password-file',
  'admin reset-admin-password': 'login password-file',
  'admin recovery': '',
  'admin recovery-operator': '',
  'admin rebuild-search': '',
}
function checkExample(file, code) {
  for (const line of code.replace(/\\\r?\n/g, ' ').split('\n')) {
    const text = /^\s*(?:[A-Z_][A-Z_0-9]*=\S+\s+)*(?:[\w./-]+\/)?pages\s+(.+)$/.exec(line)?.[1]
    if (!text) continue
    const flags = [...text.matchAll(/(?:^|\s)--([\w-]+)/g)].map((m) => m[1])
    const command = text
      .replace(/^--config(?:=|\s+)\S+\s+/, '')
      .trim()
      .split(/\s+/)
    if (command[0] === '--help' || command[0] === '--version') continue
    const name = command.slice(0, ['db', 'config', 'admin', 'folder'].includes(command[0]) ? 2 : 1).join(' ')
    const agent = Object.hasOwn(agentCommands, name)
    assert(agent || Object.hasOwn(operatorCommands, name), 'Unknown Pages command in ' + file + ' → ' + name)
    const allowed = [
      'config',
      'help',
      ...(agent
        ? 'url profile json ' + (['login', 'logout'].includes(name) ? '' : 'token-file ') + agentCommands[name]
        : operatorCommands[name]
      ).split(' '),
    ]
    for (const flag of flags)
      assert(allowed.includes(flag), 'Unknown --' + flag + ' for pages ' + name + ' in ' + file)
    examples.add(file + ':' + name)
  }
}

function checkDocument(file, doc) {
  const links = new Set()
  let figures = 0
  function visit(node) {
    if (node.type === 'image' || node.type === 'link' || node.type === 'definition') {
      const image = node.type === 'image'
      assert(
        node.type === 'definition' || (image ? node.alt : plain(node))?.trim(),
        'Missing link text in ' + file,
      )
      const dest = checkLink(file, node.url, image)
      if (dest) links.add(dest)
      if (image) figures++
    }
    if (file === 'README.md' || file.startsWith('docs/')) {
      if (node.type === 'code' || node.type === 'inlineCode') checkExample(file, node.value)
    }
    if (file.startsWith(guide)) {
      assert(
        !['html', 'imageReference', 'linkReference'].includes(node.type),
        'Use native Help links and images in ' + file,
      )
    }
    node.children?.forEach(visit)
  }
  visit(doc)
  if (file === 'README.md') {
    assert(
      figures === 2 && links.has('docs/reader.png') && links.has('docs/guide/images/versions/compare.png'),
      'Expected the reader and version comparison in README.md',
    )
    for (const dest of [guide + 'start.md', 'docs/operators/installation.md', 'docs/reference/agents.md']) {
      assert(links.has(dest), 'Missing README link to ' + dest)
    }
  }
}

// Validate literal and conditional contextual Help links, including both arms
// of permission-dependent menu choices.
function checkContextLinks() {
  const found = new Set()
  for (const file of files('web/src').filter((f) => f.endsWith('.tsx'))) {
    const text = readFileSync(resolve(root, file), 'utf8')
    if (!text.includes('<HelpLink')) continue
    const source = ts.createSourceFile(file, text, ts.ScriptTarget.Latest)
    function target(node) {
      if (node && ts.isJsxExpression(node)) return target(node.expression)
      if (node && ts.isConditionalExpression(node)) {
        target(node.whenTrue)
        target(node.whenFalse)
        return
      }
      assert(
        node && ts.isStringLiteral(node) && Object.hasOwn(tasks, node.text),
        'Unknown Help article in ' + file,
      )
      found.add(node.text)
    }
    function visit(node) {
      if (
        (ts.isJsxSelfClosingElement(node) || ts.isJsxOpeningElement(node)) &&
        node.tagName.getText(source) === 'HelpLink'
      ) {
        target(
          node.attributes.properties.find((p) => ts.isJsxAttribute(p) && p.name.text === 'article')?.initializer,
        )
      }
      ts.forEachChild(node, visit)
    }
    visit(source)
  }
  assert.deepEqual(found, new Set(articles), 'Check missing contextual Help links')
}

assert.deepEqual(
  new Set(docs.filter((f) => f.startsWith(guide))),
  new Set(articles.map((id) => guide + id + '.md')),
  'Article inventory differs from the Help routes',
)
assert.deepEqual(
  new Set(
    files('tests/guide').filter(
      (f) => f.endsWith('.mjs') && !/\/(?:capture|check|figures|journey|run|tasks)\.mjs$/.test(f),
    ),
  ),
  new Set(articles.filter((id) => id !== 'start').map((id) => 'tests/guide/' + id + '.mjs')),
  'Missing or orphaned capture workflow',
)
for (const id of team) assert(Object.hasOwn(tasks, id), 'Unknown team workflow ' + id)
for (const id of articles) checkArticle(id)
assert.deepEqual(new Set(files(guide + 'images')), referenced, 'Missing or orphaned guide figures')
for (const [file, { doc }] of source) checkDocument(file, doc)
assert.deepEqual(routes, new Set(articles.filter((id) => id !== 'start')), 'Start article must link to all tasks')
checkContextLinks()
for (const key of [
  'README.md:create-page',
  'docs/guide/publishing.md:create-page',
  'docs/guide/publishing.md:create-version',
  'docs/guide/publishing.md:list-versions',
  'docs/guide/publishing.md:activate-version',
  'docs/guide/publishing.md:receipt',
  'docs/guide/publishing.md:status',
  'docs/guide/oauth.md:login',
  'docs/guide/oauth.md:logout',
  'docs/guide/oauth.md:create-page',
]) {
  assert(examples.has(key), 'Missing CLI example ' + key)
}
console.log(
  articles.length,
  'articles,',
  referenced.size,
  'annotated figures and',
  docs.length,
  'Markdown documents checked',
)
