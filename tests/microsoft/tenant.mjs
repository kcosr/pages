// Optional operator-run acceptance. No browser launch or traffic by default.
// The operator makes all tenant and Pages configuration changes interactively.
// Never enable tracing or log HTTP bodies, signed URLs or Playwright exceptions.
import { createRequire } from 'node:module'
import { randomUUID } from 'node:crypto'
import { existsSync } from 'node:fs'
import { createInterface } from 'node:readline/promises'
import { setTimeout as pause } from 'node:timers/promises'

const { chromium, request } = createRequire(new URL('../../web/package.json',import.meta.url))('playwright')
const run = process.argv.slice(2)
if (run.length === 0 || (run.length === 1 && run[0] === '--check')) {
  console.log('Offline check. No sign-in, tenant calls or changes.')
  if (!existsSync(chromium.executablePath())) {
    console.error('Install the Chromium build selected by the web project.')
    process.exitCode = 1
  }
} else if (run.length === 1 && run[0] === '--isolated-tenant' && process.stdin.isTTY &&
           !process.env.DEBUG && !process.env.PWDEBUG) {
  await pilot()
} else {
  console.error('Live acceptance requires --isolated-tenant, an interactive terminal and disabled debugging.')
  process.exitCode = 2
}

function ensure(value) {
  if (!value) throw new Error('Unexpected acceptance result')
}
function setting(name) {
  const value=process.env['PAGES_ENTRA_TEST_' + name]
  ensure(value)
  return value
}
function uuid(value) {
  ensure(typeof value==='string' && /^[a-f0-9]{8}(-[a-f0-9]{4}){3}-[a-f0-9]{12}$/i.test(value))
  return value.toLowerCase()
}

async function pilot() {
  const terminal=createInterface({ input:process.stdin, output:process.stdout })
  let phase='validate isolated origins and IDs'
  const step=label=>{ phase=label; console.log('CHECK · '+label) }
  const interact=async label=>{
    step(label)
    await terminal.question('Press Enter when ready. ')
  }
  let browser, agent, owner, member, token, link, blocked=false
  let linksPath
  const cleanup=[]
  try {
    const origin=setting('ORIGIN')
    const url=new URL(origin)
    ensure(url.protocol==='https:' && url.origin===origin && url.port!=='80')
    const identifiers=['TENANT','CLIENT','INVITED','MAPPED','PARENT','CHILD','PROJECT','PAGE'].map(name=>uuid(setting(name)))
    ensure(new Set(identifiers).size===identifiers.length)
    const [tenant,client,invited,mapped,parent,,project,page]=identifiers
    linksPath='/pages/'+page+'/links'
    const confirm=await terminal.question('Disposable installation only. This creates a restricted link and a temporary read token. Type the isolated tenant ID to continue. ')
    ensure(confirm.trim().toLowerCase()===tenant)
    browser=await chromium.launch({ headless:false })
    agent=await request.newContext()
    const endpoint=path=>origin+'/api/v1'+path
    const fetch=async (context,path,data,headers={})=>{
      const response=await context.fetch(endpoint(path),{
        method:data?'POST':'GET',data,headers,maxRedirects:0,timeout:30000,
      })
      const status=response.status()
      const body=await response.json()
      await response.dispose()
      return {status,body}
    }
    const login=async (label,microsoft)=>{
      const tab=await browser.newPage()
      const seen=[]
      tab.on('request',req=>{
        const target=new URL(req.url())
        if (target.hostname==='login.microsoftonline.com' && target.pathname.endsWith('/oauth2/v2.0/authorize')) {
          const q=target.searchParams
          seen.push(target.protocol==='https:' && target.pathname==='/'+tenant+'/oauth2/v2.0/authorize' &&
            q.get('client_id')===client && q.get('scope')==='openid profile' &&
            q.get('code_challenge_method')==='S256' && q.get('redirect_uri')===origin+'/auth/microsoft/callback')
        }
      })
      await tab.goto(origin)
      await interact('Sign in as '+label+(microsoft?' using Sign in with Microsoft.':' using a local password.'))
      ensure(new URL(tab.url()).origin===origin)
      if(microsoft) ensure(seen[0]===true)
      const {body:session,status}=await fetch(tab.request,'/session')
      ensure(status===200 && session.multi_user && session.csrf_token)
      ensure(microsoft ? !session.local_login : session.local_login && session.administrator)
      const call=(path,data)=>fetch(tab.request,path,data,{'Origin':origin,'X-CSRF-Token':session.csrf_token})
      return {tab,session,call,async api(path,data){
        const result=await call(path,data)
        ensure(result.status===200)
        return result.body
      }}
    }
    owner=await login('the recovery administrator',false)
    step('Verify API tokens are enabled on this isolated installation')
    ensure(owner.session.allow_api_tokens===true)
    const directory=async mode=>{
      const state=await owner.api('/admin/directory')
      ensure(state.tenant_id===tenant && state.client_id===client && state.source===mode)
      ensure(state.groups.length===1 && state.groups[0].object_id===parent && state.groups[0].enabled && state.groups[0].allow_sign_in)
      ensure(state.users.every(u=>[invited,mapped].includes(u.object_id)))
      return state
    }
    step('Check the isolated tenant, parent mapping, claim lifetime and project')
    const initial=await directory('claims')
    ensure(initial.settings.external_membership_ttl==='15m' && initial.settings.jit_provisioning)
    const [group]= (await owner.api('/admin/groups')).items.filter(g=>g.source==='entra')
    const invite=initial.users.find(u=>u.object_id===invited)
    ensure(invite?.admission==='invited' && group && !group.disabled)
    const members=await owner.api('/projects/'+project+'/members')
    ensure(members.grants.length===3 &&
           members.grants.some(g=>g.principal_id===owner.session.user_id && g.role==='owner') &&
           members.grants.some(g=>g.principal_id===group.id) &&
           members.grants.some(g=>g.principal_id===invite.user_id))
    ensure((await owner.api('/pages/'+page)).project_id===project)
    const first=await login('the invited pilot',true)
    member=await login('the nested group pilot',true)
    const row=state=>state.users.find(u=>u.object_id===mapped)
    const joined=row(await directory('claims'))
    ensure(invite.user_id===first.session.user_id && joined.user_id===member.session.user_id && joined.admission==='mapped')

    step('Verify both identities and issue temporary Pages test capabilities')
    const details={access_version:(await owner.api(linksPath)).access_version,
      restricted:true,recipient_ids:[group.id],snapshot_no:null,expires_at:new Date(Date.now()+2*3600000).toISOString()}
    const review=await owner.api('/pages/'+page+'/link-preview',details)
    ensure(review.person_count===2 && review.confirmation)
    link=await owner.api(linksPath,{...details,operation_id:randomUUID(),confirmation:review.confirmation})
    ensure(link.url.startsWith(origin+'/s#'))
    const redeem=async actor=>(await actor.call('/links/redeem',{secret:link.url.split('#')[1]})).status
    ensure(await redeem(first)===200 && await redeem(member)===200)
    token=await member.api('/account/tokens',{operation_id:randomUUID(),label:'Entra pilot acceptance',
      project_ids:[project],scopes:['browse'],expires_days:1})
    const unattended=()=>fetch(agent,'/projects',undefined,{Authorization:'Bearer '+token.secret})
    const seesProject=data=>data.items.some(p=>p.id===project)
    ensure(seesProject((await unattended()).body))

    step('Wait for the fifteen-minute claims deadline without refreshing membership')
    const wait=Date.parse(joined.valid_until)-Date.now()
    ensure(wait>0 && wait<=16*60000)
    await pause(wait+2000)
    const expired=await unattended()
    ensure(expired.status===403 && expired.body.error.code==='microsoft_sign_in_required')
    ensure(expired.body.error.message.includes(origin+'/auth/microsoft/start'))
    ensure(seesProject(await first.api('/projects')) && await redeem(member)!==200)
    const renewed=await login('the same nested group pilot again',true)
    ensure(renewed.session.user_id===joined.user_id)
    member=renewed
    ensure(seesProject((await unattended()).body))
    await interact('In the owner window, enable Graph and save. Wait for both accounts to show Current.')
    const check=async()=>{
      const start=row(await directory('graph')).last_attempt_at
      await owner.api('/admin/directory/refresh',{operation_id:randomUUID(),user_id:joined.user_id})
      for(let i=0;i<60;i++){
        await pause(1000)
        const person=row(await directory('graph'))
        if(person.last_attempt_at!==start && person.next_refresh_at) return person
      }
      throw new Error('Refresh incomplete')
    }
    const test=await owner.api('/admin/directory/test',{tenant_id:tenant,client_id:client,directory_enabled:true,object_id:mapped})
    ensure(test.matched_groups.includes(parent) && await redeem(member)===200)
    await interact('Remove only the mapped pilot from the nested child group in the test tenant. Allow propagation.')
    ensure(!(await check()).last_error_code && (await unattended()).status===401 && await redeem(member)!==200)
    ensure(seesProject(await first.api('/projects')))
    await interact('Restore the nested child membership. Allow propagation.')
    ensure(!(await check()).last_error_code && seesProject((await unattended()).body) && await redeem(member)===200)
    await interact('Disable only the mapped pilot account in the test tenant. Allow propagation.')
    ensure((await check()).blocked_at && (await unattended()).status===401)
    blocked=true
    await interact('Re-enable the mapped pilot in the test tenant. Allow propagation.')
    const restored=await check()
    ensure(!restored.blocked_at && !restored.last_error_code && (await unattended()).status===401)
    await interact('Simulate a temporary service-side Microsoft connection outage on this isolated instance.')
    const recovery=await login('the recovery administrator in the new window',false)
    ensure((await recovery.api('/admin/directory')).source==='graph')
    await interact('Restore the service connection. Confirm the site and test tenant are available.')
  } catch {
    console.error('Acceptance stopped during '+phase+'. No request data was logged.')
    process.exitCode=1
  } finally {
    if(token && !blocked) {
      try { await member.api('/account/tokens/'+uuid(token.id)+'/revoke',{operation_id:randomUUID(),security:false}) }
      catch { cleanup.push('Revoke the Entra pilot acceptance token in Account and tokens.') }
    }
    if(link) {
      try { await owner.api('/links/'+uuid(link.id)+'/revoke',{operation_id:randomUUID(),access_version:(await owner.api(linksPath)).access_version}) }
      catch { cleanup.push('Revoke the temporary restricted link on the pilot page.') }
    }
    await agent?.dispose().catch(()=>{})
    await browser?.close().catch(()=>{})
    terminal.close()
    if(cleanup.length) { console.error(cleanup.join(' ')); process.exitCode=1 }
    if(process.exitCode) console.error('Check temporary credentials, links, membership, account status and network access before leaving the pilot.')
    else console.log('PASS · claims expiry, interactive recovery, Graph membership, offboarding and local recovery. Return the test installation to its initial configuration.')
  }
}
