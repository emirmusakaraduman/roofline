"use client";
import { CSSProperties, ReactNode, useEffect, useState } from "react";
import { WalletMultiButton } from "@solana/wallet-adapter-react-ui";

/** wallet-adapter butonu sunucuda farklı render olur (hydration uyarısı); yalnızca istemcide göster. */
export default function WalletButton({ children, style }: { children?: ReactNode; style?: CSSProperties }) {
  const [mounted, setMounted] = useState(false);
  useEffect(() => setMounted(true), []);
  if (!mounted) return <button className="wallet-adapter-button" style={{ ...style, opacity: 0.6 }} disabled>Cüzdan bağla</button>;
  return <WalletMultiButton style={style}>{children}</WalletMultiButton>;
}
