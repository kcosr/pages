import { createRequire } from 'node:module'
import { mkdir } from 'node:fs/promises'
import { fileURLToPath } from 'node:url'
import { resolve } from 'node:path'
import { strict as assert } from 'node:assert'

const root=fileURLToPath(new URL('../../',import.meta.url))
const {chromium}=createRequire(resolve(root,'web/package.json'))('playwright')
const filter=process.env.PAGES_GUIDE_FILTER || process.argv[2]
const origin=process.env.PAGES_GUIDE_ORIGIN
assert(origin && /^http:\/\/localhost:\d+$/.test(origin),'Use the isolated local fixture server')
export async function figure(page,name,targets,positions=[]) {
  if(filter && name.split('/')[0]!==filter)return
  await page.evaluate(async () => {
    await document.fonts.ready
    await Promise.all([...document.images].map(im=>im.decode()))
  })
  const overlay=[]
  for (const target of targets){
    await target.waitFor({state:'visible'})
    assert.equal(await target.count(),1)
    const rect=await target.boundingBox()
    const size=page.viewportSize()
    assert(rect && rect.x>=0 && rect.y>=0 && rect.x+rect.width<=size.width && rect.y+rect.height<=size.height,'Clipped callout '+target)
    const position=positions[overlay.length] ?? await target.evaluate(el=>el.closest('.actions') && el.classList.contains('primary') ? 'right' :null)
    overlay.push({...rect,position})
  }
  await page.evaluate(rects=>{
    const layer=document.createElement('div')
    layer.id='capture-calls'
    Object.assign(layer.style,{position:'fixed',inset:'0',pointerEvents:'none',zIndex:2147483647})
    ;(document.querySelector('dialog[open]:last-of-type') ?? document.body).append(layer)
    rects.forEach(({x,y,width,height,position},idx)=>{
      const box=document.createElement('div')
      Object.assign(box.style,{position:'absolute',top:y-4+'px',left:x-4+'px',width:width+8+'px',height:height+8+'px',border:'3px solid #bd3d17',borderRadius:'9px',boxShadow:'0 0 0 2px white',boxSizing:'border-box'})
      const badge=document.createElement('div')
      badge.innerText=String(idx+1)
      const pos=position ?? (y<43 && height<44?'bottom':x>=42?'left':'right')
      const at=pos==='left'?x-36:pos==='right'?x+width+9:x+width/2-13
      const top=pos==='top'?y-36:pos==='bottom'?y+height+9:y+height/2-13
      Object.assign(badge.style,{position:'absolute',left:Math.max(3,Math.min(innerWidth-30,at))+'px',top:Math.max(3,Math.min(innerHeight-30,top))+'px',height:'26px',width:'26px',color:'white',borderRadius:'100%',background:'#a12b0a',font:'bold 16px/26px sans-serif',textAlign:'center',boxShadow:'0 0 0 2px white'})
      layer.append(box,badge)
    })
  },overlay)
  const path=resolve(root,'docs/guide/images/'+name+'.png')
  await mkdir(resolve(path,'..'),{recursive:true})
  await page.screenshot({path,animations:'disabled',caret:'hide'})
  await page.locator('#capture-calls').evaluate(el=>el.remove())
  console.log(name,overlay.length,'annotations')
}
const {readFile,readdir}=await import('node:fs/promises')
const project=process.env.PAGES_FIXTURE_PROJECT
const solo=['start','accounts','library','search','publishing','review','editing','broker']
const team=['sharing','teams','microsoft','recovery']
const chapters=filter?[filter]:process.env.PAGES_UI_SCENARIO==='guide-team'?team:solo
const browser=await chromium.launch({args:['--no-sandbox']})
async function scenario(chapter){
  assert([...solo,...team].includes(chapter),'Unknown article')
  const page=await browser.newPage({baseURL:origin,viewport:chapter==='start'?{width:960,height:640}:{width:1280,height:840},locale:'en-US',timezoneId:'UTC',reducedMotion:'reduce'})
  page.setDefaultTimeout(8000)
  await page.goto('/')
  const login=page.getByLabel('Username')
  await login.fill(process.env.PAGES_FIXTURE_LOGIN)
  if(chapter==='start'){
    await figure(page,'start/sign-in',[login,page.getByLabel('Password'),page.getByRole('button',{name:'Sign in',exact:true})])
    return page.close()
  }
  await page.getByLabel('Password').fill(process.env.PAGES_FIXTURE_PASSWORD)
  const signed=page.waitForResponse(r=>r.url().endsWith('/api/v1/session')&&r.request().method()==='POST')
  await page.getByRole('button',{name:'Sign in',exact:true}).click()
  const session=await (await signed).json()
  assert(session.csrf_token,'No session')
  function request(machine){
    return async (path,data,method=data===undefined?'GET':'POST')=>{
      const headers={'Content-Type':'application/json',Origin:origin}
      if(machine)headers.Authorization='Bearer '+process.env.PAGES_TOKEN
      else headers['X-CSRF-Token']=session.csrf_token
      if(data!==undefined && !/preview$|^\/(session|views|links\/redeem|admin\/directory)/.test(path)) data={operation_id:crypto.randomUUID(),...data}
      const url=origin+'/api/v1'+path
      const r=machine?await fetch(url,{headers,method,body:JSON.stringify(data)}):await page.request.fetch(url,{method,headers,data})
      const value=await r.json()
      if(value.error)throw Error(method+' '+path+' failed '+value.error.code+' '+value.error.message)
      return value
    }
  }
  const api=request(false),agent=request(true)
  const existing=(await agent('/items?project_id='+project)).items.find(i=>i.title==='Field guides')
  const folder=existing?.id??(await agent('/folders',{project_id:project,title:'Field guides'})).id
  const files=[]
  const fixture=resolve(root,'tests/fixtures/field-guide')
  for(const path of await readdir(fixture))files.push({path,text:await readFile(resolve(fixture,path),'utf8')})
  const published=(await agent('/items?parent_id='+folder)).items.find(i=>i.title==='Through Webb’s eyes')
  const guide=published?{page_id:published.id,live_revision:published.live_revision}:await agent('/pages',{title:'Through Webb’s eyes',project_id:project,parent_id:folder,files})
  await page.goto('/')
  await page.getByRole('button',{name:'Management menu'}).waitFor()
  const {capture}=await import('./'+chapter+'.mjs')
  await capture({page,figure,api,agent,project,folder,guide,origin})
  await page.close()
}
try{for(const chapter of chapters)await scenario(chapter)}
finally{await browser.close()}
