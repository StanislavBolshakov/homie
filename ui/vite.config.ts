import { svelte } from '@sveltejs/vite-plugin-svelte'
import tailwindcss from '@tailwindcss/vite'
import { defineConfig } from 'vite'

export default defineConfig({
  // Relative URLs: the pages answer under any path.
  base: './',
  plugins: [tailwindcss(), svelte()],
  // Names without a hash: the binary names the three files it embeds.
  build: {
    rollupOptions: {
      output: { entryFileNames: 'app.js', assetFileNames: 'app[extname]' },
    },
  },
  // The development server asks the binary for the API.
  server: { proxy: { '/api': 'http://127.0.0.1:8081' } },
})
