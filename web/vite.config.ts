import { defineConfig } from 'vite'
import react from '@vitejs/plugin-react'

// Watch builds are embedded by Pages itself so that development exercises the
// same management and content origins, cookies and CSRF checks as production.
export default defineConfig({
  plugins: [react()],
  build: { assetsInlineLimit: 0 },
})
