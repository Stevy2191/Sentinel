import { StrictMode } from 'react'
import { createRoot } from 'react-dom/client'
import { QueryClientProvider } from '@tanstack/react-query'
import { RouterProvider } from 'react-router/dom'
import '@fontsource-variable/inter'
import '@fontsource-variable/jetbrains-mono'
import './theme/theme.css'
import './help/help.css'
import { createQueryClient } from './api/query-client'
import { router } from './app/router'
import { applyTheme, storedTheme, watchSystemTheme } from './theme/theme'
import { ToastProvider } from './ui'
import { watchMissingFiles, watchOldWorker } from './update/update'

applyTheme(storedTheme())
watchSystemTheme()
watchMissingFiles()
watchOldWorker()

const root = document.getElementById('root')
if (!root) throw new Error('missing #root')
createRoot(root).render(
  <StrictMode>
    <QueryClientProvider client={createQueryClient()}>
      <ToastProvider>
        <RouterProvider router={router} />
      </ToastProvider>
    </QueryClientProvider>
  </StrictMode>,
)
