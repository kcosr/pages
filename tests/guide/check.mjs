import {readdir,readFile,access} from 'node:fs/promises'
import {strict as assert} from 'node:assert'
const dir=new URL('../../docs/guide/',import.meta.url)
const files=(await readdir(dir)).filter(f=>f.endsWith('.md'))
const referenced=new Set()
assert(files.includes('start.md'))
for(const file of files){
 const md=await readFile(new URL(file,dir),'utf8')
 assert(/^# .+/m.test(md),file)
 for(const [,image,alt,href] of md.matchAll(/(!?)\[([^\]]*)\]\(([^)]+)\)/g)){
    if(href.startsWith('https://'))continue
    const url=new URL(href,dir)
    assert(url.href.startsWith(dir.href),file)
    await access(url)
    if(image){
       assert(alt.length>24 && href.startsWith('images/'+file.slice(0,-3)+'/'),href)
       const data=await readFile(url)
       assert(data.toString('ascii',1,4)==='PNG' && data.readUInt32BE(16)>300,href)
       referenced.add(href)
    }
 }
}
for(const path of await readdir(new URL('images/',dir),{recursive:true})){
 if(path.endsWith('.png'))assert(referenced.has('images/'+path),'Orphan figure '+path)
}
console.log(files.length,'articles and',referenced.size,'figures checked')
