import type { Metadata } from "next";
import { DM_Sans, Space_Grotesk } from "next/font/google";
import "./globals.css";
import Providers from "@/components/Providers";
import Shell from "@/components/Shell";

const sans = DM_Sans({ subsets: ["latin", "latin-ext"], variable: "--f-sans" });
const head = Space_Grotesk({ subsets: ["latin", "latin-ext"], variable: "--f-head" });

export const metadata: Metadata = {
  title: "Roofline — konut endeksi vadeli işlemleri (devnet)",
  description: "Denetlenmemiş — yalnızca devnet. Case-Shiller New York endeksine bağlı süresiz piyasa.",
};

export default function RootLayout({ children }: { children: React.ReactNode }) {
  return (
    <html lang="tr" className={`${sans.variable} ${head.variable}`}>
      <body>
        <Providers>
          <Shell>{children}</Shell>
        </Providers>
      </body>
    </html>
  );
}
