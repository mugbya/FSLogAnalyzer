import { StrictMode } from 'react'
import { createRoot } from 'react-dom/client'
import './index.css'
import App from './App.tsx'

createRoot(document.getElementById('root')!).render(
  <StrictMode>
    <App />
  </StrictMode>,
)

// 禁止 WebView 页面级的右键菜单与拖拽文件默认行为（桌面应用观感）
document.addEventListener('contextmenu', (e) => e.preventDefault())
document.addEventListener('dragover', (e) => e.preventDefault())
document.addEventListener('drop', (e) => e.preventDefault())
