import { StrictMode } from 'react'
import { createRoot } from 'react-dom/client'
import './theme/theme.css'
import { applyTheme, storedTheme } from './theme/theme'
import { ToastProvider } from './ui'
import { App } from './App'

applyTheme(storedTheme())

const root = document.getElementById('root')
if (!root) throw new Error('missing #root')
createRoot(root).render(
  <StrictMode>
    <ToastProvider>
      <App />
    </ToastProvider>
  </StrictMode>,
)
