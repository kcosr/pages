import { defineConfig } from 'vite'
import react from '@vitejs/plugin-react'

const target = new URL(process.env.PAGES_DEV_SERVER ?? 'http://127.0.0.1:8080')
export default defineConfig({
  plugins: [react()],
  server: {
    host: '127.0.0.1',
    port: 5173,
    strictPort: true,
    cors: false,
    proxy: {
      '^/(api|auth)/': {
        target: target.origin,
        changeOrigin: true,
        configure(proxy) {
          proxy.on('proxyReq', (req, source) => {
            if (source.headers.origin === 'http://127.0.0.1:5173') req.setHeader('Origin', target.origin)
          })
        },
      },
    },
  },
})
