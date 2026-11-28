/** @type {import('next').NextConfig} */
const nextConfig = {
  // Tauri loads the frontend from static files in ./out
  output: 'export',
  typescript: {
    ignoreBuildErrors: true,
  },
  images: {
    unoptimized: true,
  },
}

export default nextConfig
