const data = await fetch('./data.json').then(r => r.json())
document.querySelector('form').addEventListener('submit', event => {
  event.preventDefault()
  const count = document.querySelector('input').valueAsNumber
  document.querySelector('output').value = count * data.exposure + ' seconds'
})
document.querySelector('main').dataset.ready='true'
