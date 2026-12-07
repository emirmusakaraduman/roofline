/** @type {import('next').NextConfig} */
const nextConfig = {
  reactStrictMode: true,
  // Sunucu tarafı faucet anahtarı yalnızca API route'unda okunur; istemci paketine girmez.
  webpack: (config) => {
    config.resolve.fallback = { ...config.resolve.fallback, fs: false, path: false, os: false };
    return config;
  },
};
export default nextConfig;
