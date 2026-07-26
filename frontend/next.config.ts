import type { NextConfig } from "next";

const BACKEND = process.env.NAKSHA_BACKEND ?? "http://127.0.0.1:1421";

const nextConfig: NextConfig = {
  async rewrites() {
    return [{ source: "/api/:path*", destination: `${BACKEND}/:path*` }];
  },
};

export default nextConfig;
