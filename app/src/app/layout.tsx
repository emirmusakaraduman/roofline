import type { Metadata } from "next";
import { Instrument_Sans, Geist_Mono } from "next/font/google";
import "./globals.css";
import Providers from "@/components/Providers";
import Shell from "@/components/Shell";

const sans = Instrument_Sans({ subsets: ["latin", "latin-ext"], variable: "--f-sans" });
const mono = Geist_Mono({ subsets: ["latin", "latin-ext"], variable: "--f-mono" });

export const metadata: Metadata = {
  title: "Roofline — konut endeksi vadeli işlemleri (devnet)",
  description: "Denetlenmemiş — yalnızca devnet. Case-Shiller New York endeksine bağlı süresiz piyasa.",
};

export default function RootLayout({ children }: { children: React.ReactNode }) {
  return (
    <html lang="tr" className={`${sans.variable} ${mono.variable}`}>
      <body>
        <Providers>
          <Shell>{children}</Shell>
        </Providers>
      </body>
    </html>
  );
}
