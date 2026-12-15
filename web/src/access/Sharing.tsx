import { useState } from 'react'
import { Link2, Search, UserRound, UsersRound, X } from 'lucide-react'
import { mutate, query } from '../app/api'
import { type Item, type Project, type Role, useApp } from '../app/model'
import { CopyValue, Dialog, ErrorNotice, HelpLink, IconButton, shortDate, useAction, useDebounce, useList, useRead } from '../app/ui'

export function AccessDetails({item,userId}:{item:Item, userId?:string}) {
  const access = useRead<{role:string,sources:{kind:string,display_name:string,role:Role,via:string}[]}>(
    query('/items/'+item.id+'/access',{user_id:userId}))
  return access.status ?? <div className="stack compact">
    <strong>Effective role · {access.data?.role}</strong>
    {access.data?.sources.map((source,i) => <div key={i} className="row">
      <span className="grow">{source.display_name}<small>{source.kind} · {source.via}</small></span>
      <span className="tag">{source.role}</span>
    </div>)}
    <small>Removing one grant leaves any other sources of access in place.</small>
  </div>
}

export type Principal={id:string,display_name:string,kind:'user'|'group'}
type Grant={principal_id:string,display_name:string,kind:Principal['kind'],role:Exclude<Role,'owner'>}
type Grants={access_version:number,grants:Grant[]}

export function Picker({pick,usersOnly,except=[],label='Add a person or group'}:{
  pick:(principal:Principal)=>void,usersOnly?:boolean,except?:string[],label?:string
}) {
  const [input,set]=useState('')
  const q=useDebounce(input.trim())
  const list=useRead<{items:Principal[]}>(q ? query('/principals',{q}) : null)
  const items=list.data?.items.filter(p=>(!usersOnly || p.kind==='user') && !except.includes(p.id))
  return <div className="stack compact">
    <label>{label}
      <span className="filter"><Search/><input type="search" value={input} placeholder="Search by name" onChange={e=>set(e.target.value)}/></span>
    </label>
    {q && q===input.trim() && (list.status ?? <div className="options stack results">
      {items?.length?items.map(p=><button type="button" key={p.id} onClick={()=>{pick(p);set('')}}>
        {p.kind==='user'?<UserRound/>:<UsersRound/>}
        <span>{p.display_name}<small>{p.kind} · {p.id}</small></span>
      </button>):<small>No matching people or groups</small>}
    </div>)}
  </div>
}

function Roles({path,initial,item}:{path:string,initial:Grants,item?:Item}) {
  const {refresh,open}=useApp()
  const [entries,set]=useState(initial.grants)
  const [inspect,show]=useState<Principal>()
  const action=useAction()
  const changed=JSON.stringify(entries)!==JSON.stringify(initial.grants)
  return <div className="stack">
    <small>{item ? 'Direct access adds to inherited permissions. Sharing a folder also shares descendants.' : 'Project roles apply to all folders and pages. Members may have additional direct access.'}</small>
    <Picker pick={p=>set([...entries,{principal_id:p.id,display_name:p.display_name,kind:p.kind,role:'viewer'}])} except={entries.map(g=>g.principal_id)}/>
    <div>{entries.length?entries.map(g=><div className="row role-row" key={g.principal_id}>
      {g.kind==='user'?<UserRound/>:<UsersRound/>}
      <span className="grow">{g.display_name}<small>{g.kind}</small></span>
      <select aria-label={'Role for '+g.display_name} value={g.role} onChange={e=>set(entries.map(prev=>prev===g?{...g,role:e.target.value as Grant['role']}:prev))}>
        <option value="viewer">Viewer</option>
        <option value="contributor">Contributor</option>
        <option value="manager">Manager</option>
      </select>
      <IconButton label={'Remove '+g.display_name} onClick={()=>set(entries.filter(prev=>prev!==g))}><X/></IconButton>
    </div>):<small>No direct grants</small>}</div>
    <small>Viewers can read. Contributors can also view source and submit work. Managers can publish and organize.</small>
    {item && <details>
      <summary>Why can they see this?</summary>
      <Picker label="Check a person's current access" pick={show} usersOnly />
      {inspect && <div className="block stack compact">
        <b>{inspect.display_name}</b><AccessDetails item={item} userId={inspect.id}/>
      </div>}
    </details>}
    <ErrorNotice error={action.error}/>
    <div className="actions">
      <HelpLink article={item?'sharing':'teams'}/>
      <button type="button" className="primary" disabled={!changed || action.busy} onClick={()=>action.run(async()=>{
        await mutate(path,{access_version:initial.access_version,grants:entries.map(({principal_id,role})=>({principal_id,role}))},'PUT')
        open(null);refresh('Access updated')
      })}>Save access</button>
    </div>
  </div>
}

type Link={id:string,restricted:boolean,snapshot_no:number|null,expires_at:string|null,revoked_at:string|null,created_at:string,recipients:{principal_id:string,display_name:string}[]}
type Links={items:Link[],access_version:number}
function daysFromNow(n:number) {
  const d=new Date(Date.now()+n*86400000)
  return new Date(d.getTime()-d.getTimezoneOffset()*60000).toISOString().slice(0,16)
}

function ShareLinks({item}:{item:Item}) {
  const {session,refresh}=useApp()
  const [restricted,limit]=useState(session.multi_user)
  const [snapshot,setSnapshot]=useState(!session.multi_user)
  const [revision,setRevision]=useState(item.live_no ?? 1)
  const [expires,setExpiry]=useState(session.multi_user?'':daysFromNow(30))
  const [recipients,set]=useState<Principal[]>([])
  const [secret,show]=useState('')
  const path='/pages/'+item.id+'/links'
  const links=useRead<Links>(path)
  const history=useList<{revision:number,withdrawn:boolean}>(snapshot?'/pages/'+item.id+'/revisions':null)
  const action=useAction()
  const access_version=links.data?.access_version
  if (secret) return <div className="stack">
    <p><strong>Link created</strong></p>
    <p>Copy this view-only link now. For privacy it will not be shown again.</p>
    <CopyValue label="Sharing link" value={secret}/>
    <button className="primary" onClick={()=>show('')}>Done</button>
  </div>
  return <div className="stack">
    <form className="stack" onSubmit={e=>{
      e.preventDefault()
      void action.run(async()=>{
        if (!restricted && !window.confirm('Anyone who receives this link can open the published files without signing in. Create the link?')) return
        const result=await mutate<{url?:string}>(path,{
          access_version,restricted,snapshot_no:snapshot?revision:null,
          expires_at:expires?new Date(expires).toISOString():null,recipient_ids:restricted?recipients.map(p=>p.id):[],
        })
        links.retry()
        refresh()
        if (!result.url) throw new Error('The link was created but its secret is unavailable. Revoke it and create another.')
        show(result.url)
      })
    }}>
      <label>Who can use the link
        <select value={restricted?'named':'public'} onChange={e=>{
          const named=e.target.value==='named'
          limit(named);setSnapshot(!named);setExpiry(named?'':daysFromNow(30))
        }}>
          {session.multi_user && <option value="named">Restricted link</option>}
          {session.public_links && <option value="public">Anyone with the link</option>}
        </select>
      </label>
      {restricted?<><Picker pick={p=>set([...recipients,p])} except={recipients.map(p=>p.id)}/>
        {recipients.map(p=><div className="row" key={p.id}>
          <span className="grow">{p.display_name} · {p.kind}</span>
          <IconButton label={'Remove '+p.display_name} onClick={()=>set(recipients.filter(r=>r!==p))}><X/></IconButton>
        </div>)}</>:<p className="notice error">Anyone with a copy can open it without signing in.</p>}
      <p className="sub">Links are view-only. They never add a library listing.</p>
      <div className="row wrap">
        <label className="grow">Content
          <select value={snapshot?'snapshot':'live'} onChange={e=>setSnapshot(e.target.value==='snapshot')}>
            <option value="live">Live · latest published</option><option value="snapshot">Snapshot · fixed revision</option>
          </select>
        </label>
        {snapshot && <label>Revision<select value={revision} onChange={e=>setRevision(Number(e.target.value))}>
          {history.items.filter(r=>!r.withdrawn).map(r=><option key={r.revision} value={r.revision}>v{r.revision}</option>)}
        </select></label>}
        {history.more}
      </div>
      {snapshot && history.status}
      <label>Expiry (optional, local time)<input value={expires} type="datetime-local" onChange={e=>setExpiry(e.target.value)}/></label>
      <div className="actions"><HelpLink article="sharing"/>
        <button className="primary" disabled={action.busy || !links.data || (restricted&&!recipients.length) || (snapshot&&!history.items.some(r=>r.revision===revision&&!r.withdrawn))}>
          <Link2/>Create link</button>
      </div>
    </form>
    <ErrorNotice error={action.error}/>
    <h3>Existing links</h3>
    {links.status ?? (links.data?.items.length?links.data.items.map(link=><div className="row" key={link.id}>
      <div className="grow">{link.restricted?'Restricted':'Anyone'} · {link.snapshot_no?'Snapshot v'+link.snapshot_no:'Live'}
        {link.restricted && <small>{link.recipients.map(r=>r.display_name).join(', ')}</small>}
        <small>Created {shortDate(link.created_at)}</small>
        <small>{link.revoked_at?'Revoked':link.expires_at?'Expires '+shortDate(link.expires_at):'No expiry'}</small></div>
      {!link.revoked_at && <button className="danger" disabled={action.busy} onClick={()=>action.run(async()=>{
        if (!window.confirm('Revoke this link for every recipient?')) return
        await mutate('/links/'+link.id+'/revoke',{access_version})
        links.retry();refresh('Link revoked')
      })}>Revoke</button>}
    </div>):<small>No links yet</small>)}
  </div>
}

function ProjectSettings({project}:{project:Project}) {
  const {open,go,refresh}=useApp()
  const [name,setName]=useState(project.name)
  const [owner,setOwner]=useState<Principal>()
  const action=useAction()
  const url='/projects/'+project.id
  return <div className="stack">
    <label>Project name<input required value={name} onChange={e=>setName(e.target.value)}/></label>
    <button className="border" disabled={!name.trim() || name===project.name || action.busy} onClick={()=>action.run(async()=>{
      await mutate(url,{access_version:project.access_version,name},'PATCH')
      open(null);refresh('Project renamed')
    })}>Rename project</button>
    <h3>Transfer ownership</h3>
    <Picker usersOnly pick={setOwner} label="New owner" except={[project.owner_id]}/>
    {owner && <button className="danger border" disabled={action.busy} onClick={()=>action.run(async()=>{
      if (!window.confirm('Give '+owner.display_name+' full control over '+project.name+'? You may lose your own access.')) return
      await mutate(url+'/transfer-owner',{access_version:project.access_version,owner_id:owner.id})
      go('/');refresh('Ownership transferred')
    })}>Transfer to {owner.display_name}</button>}
    <ErrorNotice error={action.error}/>
  </div>
}

export function Sharing({item,project}:{item?:Item,project?:Project}) {
  const {open,session}=useApp()
  const [tab,setTab]=useState(session.multi_user?'access':'links')
  const path=item?'/items/'+item.id+'/grants':'/projects/'+project!.id+'/members'
  const roles=useRead<Grants>(tab==='access'?path:null)
  return <Dialog title={project?'Manage '+project.name:'Share '+item!.title} close={()=>open(null)}>
    <div className="stack">
      {session.multi_user && <div className="row tabs">
        <button aria-pressed={tab==='access'} onClick={()=>setTab('access')}>{project?'Members':'Library access'}</button>
        {item?.kind==='page' && <button aria-pressed={tab==='links'} onClick={()=>setTab('links')}>Links</button>}
        {project && <button aria-pressed={tab==='project'} onClick={()=>setTab('project')}>Project settings</button>}
      </div>}
      {tab==='links' && item ? <ShareLinks item={item}/> : tab==='project' && project ? <ProjectSettings project={project}/> :
        roles.status ?? (roles.data && <Roles path={path} initial={roles.data} item={item}/>)}
    </div>
  </Dialog>
}
