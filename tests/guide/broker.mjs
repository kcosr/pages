import { strict as assert } from 'node:assert'

// Create a fresh credential only on the isolated guide installation. Its secret
// never enters a screenshot, command-line argument or guide.
export async function capture({page,figure,project,folder}) {
  const upstream = process.env.PAGES_GUIDE_BROKER_ORIGIN
  assert(/^http:\/\/127\.0\.0\.2:\d+$/.test(upstream))
  const button = name=>page.getByRole('button',{name,exact:true})
  await page.goto('/account')
  await button('New token').click()
  await page.getByLabel('Token name').fill('Observation assistant')
  const route = page.getByRole('dialog').locator('select')
  await route.selectOption('broker')
  const submit = page.getByRole('checkbox',{name:'Submit drafts'}).locator('..')
  await figure(page,'broker/route',[route,submit])
  const issued = page.waitForResponse(r=>r.url().endsWith('/api/v1/account/tokens') && r.request().method()==='POST')
  await button('Create token').click()
  await button('Done').click()
  await page.getByLabel('Agent token',{exact:true}).waitFor({state:'detached'})
  const {secret:bearer,id:tokenId} = await (await issued).json()
  assert(bearer)
  // Supply the same personal request that Broker sends to the private listener.
  // The actual managed adapter and credential lifecycle run in broker_live.rs.
  const call = async (name,args)=>{
    const result=await fetch(upstream+'/mcp',{
      method:'POST',
      headers:{
        Authorization:'Bearer '+bearer,
        'Content-Type':'application/json',
        Accept:'application/json, text/event-stream',
        'MCP-Protocol-Version':'2025-11-25'
      },
      body:JSON.stringify({jsonrpc:'2.0',id:1,method:'tools/call',params:{name,arguments:args}})
    })
    assert.equal(result.status,200)
    const body = await result.json()
    assert.equal(body.result.isError,false)
    return body.result.structuredContent
  }
  const row=page.locator('.credential-row').filter({hasText:'Observation assistant'})
  await row.getByRole('button',{name:'Test connection'}).click()
  const command=page.getByLabel('Connection test command')
  assert.equal(await command.inputValue(), 'pages check-connection --via broker --token-id '+tokenId+' --json')
  assert.deepEqual(await call('check_connection',{token_id:tokenId}),{verified:true,ingress:'broker'})
  await figure(page,'broker/test',[command,button('Copy')],['left','right'])
  await button('Done').click()
  const receipt=await call('create_page',{
    operation_id:crypto.randomUUID(),project_id:project,parent_id:folder,
    title:'Observation log',draft_only:true,message:'Check the observation times',
    files:[{path:'index.html',text:'<!doctype html><title>Observation log</title><h1>Orion</h1><p>Begin at 20:00 UTC.</p>'}]
  })
  assert.equal(receipt.status,'pending')
  assert.deepEqual(await call('get_operation',{operation_id:receipt.operation_id}),receipt)
  await page.reload()
  await figure(page,'broker/connection',[
    row.getByText('Observation assistant',{exact:true}),row.getByRole('button',{name:'Test connection'})
  ])
  await page.goto(receipt.review_url)
  await figure(page,'broker/proposal',[
    page.getByText('pending',{exact:true}),
    page.locator('.review > div').filter({hasText:'Observation assistant'}),
    page.locator('.review-audience')
  ])
}
