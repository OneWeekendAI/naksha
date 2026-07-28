import type { NextConfig } from "next";

const BACKEND = process.env.NAKSHA_BACKEND;

const nextConfig: NextConfig = {
  async rewrites() {
    return [{ source: "/api/:path*", destination: `${BACKEND}/:path*` }];
  },
};

export default nextConfig;
