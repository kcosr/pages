import { strict as assert } from 'node:assert'
import { execFile } from 'node:child_process'
import { cp, readFile, writeFile } from 'node:fs/promises'
import { join } from 'node:path'
import { fileURLToPath } from 'node:url'
import { promisify } from 'node:util'

const guideDirectory = fileURLToPath(new URL('../fixtures/field-guide/', import.meta.url))
const run = promisify(execFile)

export async function capture({page, project, folder, figure}) {
  const button = name => page.getByRole('button',{name,exact:true})
  await page.goto('/new?project='+project+'&folder='+folder)
  const title = page.getByLabel('Page title')
  await title.fill('Night sky workbook')
  page.once('dialog',dialog=>dialog.accept())
  await page.locator('input[aria-label="Import folder"]').setInputFiles(guideDirectory)
  await page.locator('.file-choice').filter({hasText:'stars.js'}).waitFor()
  await page.locator('.file-choice').filter({hasText:'index.html'}).click()
  await page.getByLabel('Change summary').fill('Add the night sky photograph calculator')
  await figure(page,'publishing/folder',[
    title, button('Import folder'), button('Preview')
  ], ['left','bottom','top'])
  await button('Save draft').click()
  await page.getByRole('status').filter({hasText:'Private draft saved'}).waitFor()
  await button('Request review').click()
  await figure(page,'publishing/submit',[page.getByRole('dialog').locator('.actions')])
  await button('Cancel').click()
  await button('Discard draft').click()
  await page.getByRole('dialog').getByRole('button',{name:'Discard draft'}).click()
  await page.waitForURL('**/drafts')
  const cli = async (...args) => {
    const env = {...process.env, XDG_STATE_HOME: process.env.PAGES_FIXTURE_TMP}
    const {stdout} = await run(env.PAGES_BINARY,[...args,'--json'],{env})
    return JSON.parse(stdout)
  }
  const published = await cli('publish',guideDirectory,'--name','Night sky atlas','--parent',folder)
  assert.equal(published.status,'published')
  const next = join(process.env.PAGES_FIXTURE_TMP,'observer')
  await cp(guideDirectory,next,{recursive:true})
  const html=join(next,'index.html')
  await writeFile(html,(await readFile(html,'utf8')).replace('The night sky','A guide to the night sky'))
  const proposal = await cli('publish',next,'--page',published.page_id,
    '--expected-revision','1','--message','Review the calculator before the next observing session')
  assert.equal(proposal.status,'pending')
  assert.deepEqual(await cli('receipt','--operation',proposal.operation_id),proposal)
  await page.goto(proposal.review_url)
  await figure(page,'publishing/receipt',[
    page.getByText('pending',{exact:true}),page.getByText(/Based on v1/).locator('..'),page.locator('.review-audience')
  ])
}
