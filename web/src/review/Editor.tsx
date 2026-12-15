import { useEffect, useRef, useState } from 'react'
import { Eye, FilePlus, FolderUp, Pencil, Redo, Save, Search, Trash2, Undo, Upload } from 'lucide-react'
import { Failure, get, mutate, query } from '../app/api'
import { useApp, type Item } from '../app/model'
import { Busy, Dialog, ErrorNotice, HelpLink, IconButton, bytes, shortDate, useAction, useList } from '../app/ui'
import { Frame } from '../viewer/Frame'
import type { Draft } from './Review'
import { decode, encode, loadFile, normalized, pack, raster, sorted, textual, validate, type Package, type Source } from './files'
import './editing.css'

type Working = Draft & {warnings:string[]}
type Loaded = {files:Source[],title:string,pageId?:string,base:number|null,readUrl:string,draft?:Working,message?:string|null}
const starter = encode(`<!doctype html>
<html lang="en">
<head>
  <meta charset="utf-8">
  <meta name="viewport" content="width=device-width, initial-scale=1">
  <title>My page</title>
</head>
<body>
  <h1>My page</h1>
</body>
</html>
`)

async function source(pageId:string, draftId?:string):Promise<Loaded> {
  if (!pageId) return {files:[{path:'index.html',size:starter.length,bytes:starter}],title:'',base:null,readUrl:''}
  if (draftId) {
    const working=new URLSearchParams(location.search).get('from')!=='proposal'
    const url=(working?'/editor/drafts/':'/submissions/')+draftId
    const draft=await get<Working & Package>(url)
    if (draft.page_id!==pageId || !draft.can_edit) throw new Error('This draft cannot be edited.')
    const {files}=working ? draft : await get<Package>(url+'/files')
    return {title:draft.title,pageId,base:draft.base_revision,readUrl:url+'/files',files,message:draft.message,draft:working?draft:undefined}
  }
  const page=await get<Item>('/pages/'+pageId)
  if (!page.live_no || !page.allowed_actions.includes('submit')) throw new Error('You need permission to edit this page.')
  const readUrl=query('/pages/'+pageId+'/files',{revision:page.live_no})
  const {files}=await get<Package>(readUrl)
  return {files,title:page.title,pageId,base:page.live_no,readUrl}
}

export default function Editor() {
  const {route}=useApp()
  const [loaded,set]=useState<Loaded>()
  const [error,fail]=useState<unknown>()
  useEffect(()=>{
    let active=true
    source(route.type==='new'?'':route.id,route.source).then(x=>{if(active)set(x)}, e=>{if(active)fail(e)})
    return ()=>{active=false}
  },[route])
  if (error) return <ErrorNotice error={error}/>
  return loaded?<Workspace initial={loaded}/>:<Busy>Loading files…</Busy>
}

function Workspace({initial}:{initial:Loaded}) {
  const {dirty,session,go,message,route,refresh}=useApp()
  const [draft,setDraft]=useState(initial.draft)
  const [files,setFiles]=useState(initial.files)
  const [selected,choose]=useState('index.html')
  const [title,name]=useState(initial.title)
  const [note,setNote]=useState(initial.message ?? '')
  const [base,setBase]=useState(initial.base)
  const [supersedes,replace]=useState('')
  const [progress,status]=useState('')
  const [preview,show]=useState(false)
  const [stale,conflict]=useState<{page:Item,live:Package}>()
  const [modified,setModified]=useState(!initial.draft && !!route.source)
  const [modal,ask]=useState<'submit'|'discard'|'remove'|'rename'|'new'>()
  const [path,rename]=useState('')
  const [find,queryText]=useState('')
  const [loaded,setLoaded]=useState<{file:Source,bytes:Uint8Array<ArrayBuffer>}>()
  const [asset,setAsset]=useState<string>()
  const [readError,problem]=useState<unknown>()
  const fileInput=useRef<HTMLInputElement>(null)
  const replaceInput=useRef<HTMLInputElement>(null)
  const editor=useRef<HTMLTextAreaElement>(null)
  const directory=useRef<HTMLInputElement>(null)
  const task=useAction()
  const [pageId,setPageId]=useState(initial.pageId)
  const [readUrl,setReadUrl]=useState(initial.readUrl)
  const pending=useList<Draft>(pageId && modal==='submit'?query('/drafts',{page_id:pageId,status:'pending'}):null)
  const current=files.find(file=>file.path===selected)!
  const data=current.bytes ?? (loaded?.file===current ? loaded.bytes : undefined)
  const text=data && textual(selected)?decode(data):undefined
  const unsaved=modified || (!draft && !initial.pageId)
  const size=files.reduce((n,file)=>n+file.size,0)
  const update=(next:Source[])=>{
    validate(next)
    setFiles(sorted(next))
    setModified(true)
  }
  useEffect(()=>{dirty.current=modified;return ()=>{dirty.current=false}},[dirty,modified])
  useEffect(()=>{
    let object:string|undefined
    let active=true
    setAsset(undefined)
    problem(undefined)
    if (current.bytes && textual(current.path)) return
    loadFile(readUrl,current).then(bytes=>{
      if (!active) return
      if (textual(current.path)) decode(bytes)
      if (raster(current.path)) {
        object=URL.createObjectURL(new Blob([bytes],{type:'image/'+current.path.split('.').at(-1)}))
        setAsset(object)
      }
      setLoaded({file:current,bytes})
    }).catch(cause=>{if(active)problem(cause)})
    return ()=>{active=false;if(object)URL.revokeObjectURL(object)}
  },[current,readUrl])
  async function save() {
    if (draft && !modified) return draft
    if (!title.trim()) throw new Error('Name this page before saving.')
    const destination=pageId ? {target_page_id:pageId} : {
      project_id:route.project ?? (route.parent?null:session.project_id),parent_id:route.parent ?? null
    }
    try {
      const payload=await pack(files,readUrl,destination,status)
      status('Saving the draft')
      const saved=await mutate<Working>('/editor/drafts',{
        ...payload, message:note.trim()||undefined,
        ...(pageId?{page_id:pageId,expected_revision:base,replaces_submission_id:draft?.submission_id}:{...destination,title}),
      })
      setDraft(saved)
      setPageId(saved.page_id)
      setReadUrl('/editor/drafts/'+saved.submission_id+'/files')
      setFiles(files.map(file=>({...file,original:file.path})))
      setModified(false)
      dirty.current=false
      history.replaceState({},'',query('/p/'+saved.page_id+'/edit',{draft:saved.submission_id}))
      message('Private draft saved')
      return saved
    } catch(e) {
      if (pageId && e instanceof Failure && e.status===409) {
        const page=await get<Item>('/pages/'+pageId)
        if (page.live_no && page.live_no!==base) {
          const live=await get<Package>(query('/pages/'+pageId+'/files',{revision:page.live_no}))
          conflict({page,live})
        }
      }
      throw e
    } finally {status('')}
  }
  async function importFiles(input:HTMLInputElement, replacing=false) {
    const picked=Array.from(input.files??[])
    input.value=''
    if (!picked.length) return
    let next=files.slice()
    const imported:Source[]=[]
    for (const file of picked) {
      const path=normalized(replacing ? selected : file.webkitRelativePath?file.webkitRelativePath.slice(file.webkitRelativePath.indexOf('/')+1):file.name)
      if (file.size>10485760 || imported.reduce((n,f)=>n+f.size,0)+file.size>26214400) throw new Error('Imported files exceed the package limits.')
      const bytes=new Uint8Array(await file.arrayBuffer())
      if (textual(path)) decode(bytes)
      imported.push({path,size:bytes.length,bytes})
    }
    const conflicts = imported.filter(f=>next.some(old=>old.path===f.path))
    if (conflicts.length && !window.confirm('Replace these files?\n'+conflicts.map(f=>f.path).join('\n'))) return
    next=next.filter(f=>!imported.some(file=>file.path===f.path))
    update([...next,...imported])
    choose(imported[0]!.path)
  }
  function askFor(newAction:typeof modal) {
    task.clear()
    rename(newAction==='rename'?selected:'')
    ask(newAction)
  }
  const runSave=()=>task.run(async()=>{await save()})
  const stem = pageId?'/p/'+pageId:''
  return <div className="editor stack" onKeyDown={e=>{
    if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase()==='s') {e.preventDefault();void runSave()}
  }}>
    <fieldset disabled={task.busy} className="stack">
      <div className="row wrap">
        {pageId ? <h1 className="grow">{title}</h1> :
          <label className="grow">Page title<input required maxLength={200} placeholder="Name your page" value={title} onChange={e=>{name(e.target.value);setModified(true)}}/></label>}
        <HelpLink article="editing"/>
        <button className="border" onClick={()=>task.run(async()=>{await save();show(true)})}><Eye/>Preview</button>
        <button className="border" disabled={!unsaved && !!draft} onClick={runSave}><Save/>Save draft</button>
        <button className="primary" onClick={()=>task.run(async()=>{await save();ask('submit')})}>Request review</button>
      </div>
      <div className="row wrap"><small className="grow">{progress || (modified ? 'Unsaved changes' : draft ? 'Private draft saved' : 'No changes')} · {base?'Based on v'+base:'New page'} · {files.length}/256 files · {bytes(size)} / 25 MiB · 10 MiB per file</small>
        {draft && <button className="danger" onClick={()=>askFor('discard')}>Discard draft</button>}</div>
      {!modal && <ErrorNotice error={task.error}/>}
      {draft?.warnings?.map((warning,i)=><p key={i} className="notice">{warning}</p>)}
      <div className="files">
        <section className="file-list">
          <div className="row">
            <b className="grow">Files</b>
            <IconButton label="New file" onClick={()=>askFor('new')}><FilePlus/></IconButton>
            <IconButton label="Add files" onClick={()=>fileInput.current?.click()}><Upload/></IconButton>
            <IconButton label="Import folder" onClick={()=>directory.current?.click()}><FolderUp/></IconButton>
          </div>
          <input hidden aria-label="Add files" type="file" multiple ref={fileInput} onChange={e=>task.run(()=>importFiles(e.target))}/>
          <input hidden aria-label="Import folder" type="file" multiple ref={input=>{directory.current=input;input?.setAttribute('webkitdirectory','')}} onChange={e=>task.run(()=>importFiles(e.target))}/>
          <input hidden aria-label="Replace file" type="file" ref={replaceInput} onChange={e=>task.run(()=>importFiles(e.target,true))}/>
          <div className="scroll">
            {files.map(f=><button key={f.path} className="file-choice" aria-current={f.path===selected?'page':undefined} onClick={()=>choose(f.path)}>
              <span className="grow">{f.path}<small>{bytes(f.size)}</small></span></button>)}
          </div>
        </section>
        <section className="file-editor">
          <div className="row wrap controls"><strong className="grow">{selected}</strong>
            <IconButton label="Rename file" disabled={selected==='index.html'} onClick={()=>askFor('rename')}><Pencil/></IconButton>
            <IconButton label="Replace file" onClick={()=>replaceInput.current?.click()}><Upload/></IconButton>
            <IconButton label="Remove file" disabled={selected==='index.html'} onClick={()=>askFor('remove')}><Trash2/></IconButton>
          </div>
          <small>{current.media_type ?? (textual(selected)?'UTF-8':'Binary')} · {bytes(current.size)} {current.sha256 && '· '+current.sha256}</small>
          {readError ? <ErrorNotice error={readError}/> : text!==undefined ? <>
            <div className="row wrap controls">
              <label className="filter"><Search/><input type="search" aria-label="Find text" placeholder="Find text" value={find} onChange={e=>queryText(e.target.value)}/></label>
              <button disabled={!find} onClick={()=>{
                const input=editor.current!
                const match=input.value.indexOf(find,input.selectionEnd)
                const from=match<0 ? input.value.indexOf(find) : match
                if (from<0) return message('No matches')
                input.focus()
                input.setSelectionRange(from,from+find.length)
                input.scrollTop=Math.max(0,(input.value.slice(0,from).split('\n').length-3)*21)
              }}>Find next</button>
              <IconButton label="Undo" onClick={()=>{editor.current?.focus(); document.execCommand('undo')}}><Undo/></IconButton>
              <IconButton label="Redo" onClick={()=>{editor.current?.focus(); document.execCommand('redo')}}><Redo/></IconButton>
            </div>
            <textarea key={selected} className="source mono" ref={editor} aria-label="File contents" autoComplete="off" autoCapitalize="off" spellCheck={false}
              value={text} onChange={e=>{
                const bytes=encode(e.target.value)
                setFiles(files.map(f=>f===current?{path:f.path,size:bytes.length,bytes}:f))
                setModified(true)
              }}/>
          </> : asset?<img className="asset" src={asset} alt={selected}/>:data?<p className="notice">Use Replace file to upload a new version of this asset.</p>:<Busy/>}
        </section>
      </div>
      <label>Change summary<input placeholder="What changed?" maxLength={1000} value={note} onChange={e=>{setNote(e.target.value);setModified(true)}}/></label>
    </fieldset>
    {modal && <Dialog title={{submit:'Request review',discard:'Discard this draft?',remove:'Remove file?',rename:'Rename file',new:'New text file'}[modal]} close={()=>askFor(undefined)} locked={task.busy}>
      <form className="stack" onSubmit={e=>{
        e.preventDefault()
        void task.run(async()=>{
          if (modal==='submit' && draft) {
            await mutate('/editor/drafts/'+draft.submission_id+'/submit',{manifest_hash:draft.manifest_hash,supersedes_pending_id:supersedes||undefined})
            dirty.current=false
            go('/review/'+draft.submission_id,true)
            refresh('Ready for review')
          } else if (modal==='discard' && draft) {
            await mutate('/editor/drafts/'+draft.submission_id+'/discard')
            dirty.current=false
            go(draft.live_revision?stem:'/drafts',true)
            refresh('Draft discarded')
          } else if (modal==='remove' && selected!=='index.html') {
            update(files.filter(f=>f!==current));choose('index.html')
          } else {
            const next=normalized(path)
            if (modal==='new' && !textual(next)) throw new Error('Enter a text file name, or use Add files for binary assets.')
            if (modal==='rename' && textual(selected)!==textual(next)) throw new Error('Keep the same file type, or use Add files.')
            update(modal==='new'?[...files,{path:next,size:0,bytes:new Uint8Array()}]:
              files.map(f=>f===current?{...f,path:next,original:f.original ?? f.path}:f))
            choose(next)
          }
          ask(undefined)
        })
      }}>
        {modal==='submit' ? <>
          <p>Reviewers will see the saved package and change summary. The live version stays unchanged until a reviewer publishes.</p>
          {pending.items.some(p=>p.can_edit && p.base_revision===base) &&
            <label>Previous proposal<select value={supersedes} onChange={e=>replace(e.target.value)}>
              <option value="">Keep my existing proposals</option>
              {pending.items.filter(p=>p.can_edit && p.base_revision===base).map(p=><option key={p.submission_id} value={p.submission_id}>Replace {shortDate(p.submitted_at)} · {p.message}</option>)}
            </select></label>}
          {pending.more}
        </> : modal==='remove'?<p>Remove {selected} from this working copy?</p> : modal==='discard'?<p>This closes your saved draft and discards unsaved edits.</p>:
          <label>Relative path<input autoFocus required value={path} onChange={e=>rename(e.target.value)} placeholder="scripts/chart.js"/></label>}
        <ErrorNotice error={task.error}/>
        <div className="actions"><button type="button" onClick={()=>askFor(undefined)}>Cancel</button>
          <button disabled={task.busy} className={'primary '+(['discard','remove'].includes(modal)?'danger':'')}>{{submit:'Submit for review',discard:'Discard draft',remove:'Remove',rename:'Rename',new:'Add file'}[modal]}</button></div>
      </form>
    </Dialog>}
    {preview && draft && <Dialog title="Private preview" large close={()=>show(false)}><Frame target={{submission_id:draft.submission_id}}/></Dialog>}
    {stale && <Dialog title="The live version changed" close={()=>conflict(undefined)}>
      <div className="stack">
        <p>Compare these files with v{stale.page.live_no}. A new draft uses your entire package. Any live files missing from your copy will be removed on publication.</p>
        {files.map(file=><small key={file.path}>{file.path} · {file.sha256 && file.sha256===stale.live.files.find(f=>f.path===file.path)?.sha256?'Unchanged':'Check changes'}</small>)}
        {stale.live.files.filter(f=>!files.some(file=>file.path===f.path)).map(f=><small key={f.path}>{f.path} · Removed</small>)}
        <button onClick={()=>{setBase(stale.page.live_no);setDraft(undefined);setModified(true);conflict(undefined);task.clear()}}>Use my files in a fresh draft against v{stale.page.live_no}</button>
      </div>
    </Dialog>}
  </div>
}
