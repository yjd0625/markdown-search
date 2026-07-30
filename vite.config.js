import { defineConfig } from 'vite';

export default defineConfig({
  // 相对路径，保证打包后的前端资源在单文件 exe 内正确加载
  base: './',
  clearScreen: false,
  server: {
    port: 1420,
    strictPort: true,
    host: false,
  },
  build: {
    outDir: 'dist',
    target: 'es2021',
    sourcemap: false,
  },
});
