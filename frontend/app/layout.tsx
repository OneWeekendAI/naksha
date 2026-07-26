import type { Metadata } from "next";
import "./globals.css";

export const metadata: Metadata = {
  title: "Naksha",
  description: "Fill the form. Get a draft MVP plan. Correct it until it's right.",
};

export default function RootLayout({ children }: { children: React.ReactNode }) {
  return (
    <html lang="en" className="h-full antialiased">
      <body className="min-h-full" suppressHydrationWarning>{children}</body>
    </html>
  );
}
