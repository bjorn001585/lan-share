import type { Metadata, Viewport } from 'next'
import { Geist, Geist_Mono } from 'next/font/google'
import './globals.css'

const _geist = Geist({ subsets: ['latin', 'cyrillic'] })
const _geistMono = Geist_Mono({ subsets: ['latin', 'cyrillic'] })

export const metadata: Metadata = {
  title: 'LAN Share — обмен файлами в локальной сети',
  description: 'Обмен файлами между устройствами в одной локальной сети',
}

export const viewport: Viewport = {
  colorScheme: 'light dark',
  themeColor: [{ media: '(prefers-color-scheme: light)', color: '#f4f5f7' }, { media: '(prefers-color-scheme: dark)', color: '#0e1014' }],
  userScalable: false,
}

export default function RootLayout({
  children,
}: Readonly<{
  children: React.ReactNode
}>) {
  return (
    <html lang="ru" className="bg-background" suppressHydrationWarning>
      <body className="antialiased">{children}</body>
    </html>
  )
}
