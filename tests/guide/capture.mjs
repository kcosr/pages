import { createRequire } from 'node:module'
import { mkdir } from 'node:fs/promises'
import { fileURLToPath } from 'node:url'
import { resolve } from 'node:path'
import { strict as assert } from 'node:assert'

const root=fileURLToPath(new URL('../../',import.meta.url))
const {chromium}=createRequire(resolve(root,'web/package.json'))('playwright')
const filter=process.argv[2]
const origin=process.env.PAGES_GUIDE_ORIGIN
assert(origin && /^http:\/\/localhost:\d+$/.test(origin),'Use the isolated local fixture server')
export async function figure(page,name,targets) {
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
    overlay.push(rect)
  }
  await page.evaluate(rects=>{
    const layer=document.createElement('div')
    layer.id='capture-calls'
    Object.assign(layer.style,{position:'fixed',inset:'0',pointerEvents:'none',zIndex:2147483647})
    document.body.append(layer)
    rects.forEach(({x,y,width,height},idx)=>{
      const box=document.createElement('div')
      Object.assign(box.style,{position:'absolute',top:y-4+'px',left:x-4+'px',width:width+8+'px',height:height+8+'px',border:'3px solid #bd3d17',borderRadius:'9px',boxShadow:'0 0 0 2px white',boxSizing:'border-box'})
      const badge=document.createElement('div')
      badge.innerText=String(idx+1)
      const at=x>=42?x-36:Math.min(innerWidth-30,x+width+8)
      Object.assign(badge.style,{position:'absolute',left:at+'px',top:Math.max(3,y+height/2-13)+'px',height:'26px',width:'26px',color:'white',borderRadius:'100%',background:'#a12b0a',font:'bold 16px/26px sans-serif',textAlign:'center',boxShadow:'0 0 0 2px white'})
      layer.append(box,badge)
    })
  },overlay)
  const path=resolve(root,'docs/guide/images/'+name+'.png')
  await mkdir(resolve(path,'..'),{recursive:true})
  await page.screenshot({path,animations:'disabled',caret:'hide'})
  await page.locator('#capture-calls').evaluate(el=>el.remove())
  console.log(name,overlay.length,'annotations')
}
const browser=await chromium.launch({args:['--no-sandbox']})
try {
 const page=await browser.newPage({baseURL:origin,viewport:{width:960,height:640},locale:'en-US',timezoneId:'UTC',reducedMotion:'reduce'})
 await page.goto('/')
 const login=page.getByLabel('Username')
 await login.fill('ada')
 await figure(page,'start/sign-in',[login,page.getByLabel('Password'),page.getByRole('button',{name:'Sign in',exact:true})])
} finally {await browser.close()}
