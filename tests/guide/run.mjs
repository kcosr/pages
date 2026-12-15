import { spawnSync } from 'node:child_process'
import { fileURLToPath } from 'node:url'
import { tasks, team } from './tasks.mjs'

const root=fileURLToPath(new URL('../../',import.meta.url))
const chapters=[...Object.keys(tasks),'journey']
const args=process.argv.slice(2)
const help=[
  'npm run guide:capture -- [--check] [ARTICLE]',
  'With no article, run every chapter and the reader journey.',
  'Use --check to exercise captures in memory and report changes without writing files.',
  'Use --list to print the available article IDs. Use --help for these instructions.',
].join('\n')
if(args.length===1 && args[0]==='--help') {
  console.log(help)
} else if(args.length===1 && args[0]==='--list'){
  console.log(chapters.join('\n'))
} else {
  const check=args.includes('--check')
  const chosen=args.filter(a=>a!=='--check')
  if(chosen.length>1 || args.length!==chosen.length+Number(check) || chosen.some(c=>!chapters.includes(c))){
    console.error(help)
    process.exit(2)
  }
  if(Object.keys(process.env).some(k=>/^(DATABASE_URL|PAGES_OWNER_DATABASE_URL)(_FILE)?$/.test(k))){
    throw Error('Unset service database settings. Screenshots use an isolated database.')
  }
  for(const chapter of chosen.length?chosen:chapters){
    const scenario=chapter==='journey'?'journey':team.has(chapter)?'guide-team':'guide'
    console.log(check?'Checking':'Capturing',chapter)
    const result=spawnSync('cargo',['test','--locked','--test','live','--','--nocapture'], {
      cwd:root,stdio:'inherit',env:{...process.env,PAGES_UI_SCENARIO:scenario,PAGES_CAPTURE:check?'0':'1',PAGES_GUIDE_FILTER:chapter}
    })
    if(result.error)throw result.error
    if(result.status!==0)throw Error('Capture failed for '+chapter)
  }
}
