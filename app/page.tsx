import { AppShell } from '@/components/lanshare/app-shell'
import { NotifyProvider } from '@/components/lanshare/notify'

export default function Page() {
  return (
    <NotifyProvider>
      <AppShell />
    </NotifyProvider>
  )
}
