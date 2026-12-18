/** @type {import('next').NextConfig} */
const nextConfig = {
  // Tauri loads the frontend from static files in ./out
  output: 'export',
  images: {
    unoptimized: true,
  },
}

export default nextConfig
