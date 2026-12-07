"use client";
import { ReactNode, useMemo } from "react";
import { ConnectionProvider, WalletProvider } from "@solana/wallet-adapter-react";
import { WalletModalProvider } from "@solana/wallet-adapter-react-ui";
import { PhantomWalletAdapter } from "@solana/wallet-adapter-phantom";
import { SolflareWalletAdapter } from "@solana/wallet-adapter-solflare";
import { RPC_URL } from "@/lib/config";
import { RooflineProvider } from "@/lib/useRoofline";
import { TestWalletAdapter } from "@/lib/testWallet";

export default function Providers({ children }: { children: ReactNode }) {
  const wallets = useMemo(() => {
    const w: any[] = [new PhantomWalletAdapter(), new SolflareWalletAdapter()]; // eslint-disable-line @typescript-eslint/no-explicit-any
    const t = process.env.NEXT_PUBLIC_TEST_WALLET_SECRET; // yalnızca test (bkz. testWallet.ts)
    if (t) w.unshift(new TestWalletAdapter(t));
    return w;
  }, []);
  return (
    <ConnectionProvider endpoint={RPC_URL}>
      <WalletProvider wallets={wallets} autoConnect>
        <WalletModalProvider>
          <RooflineProvider>{children}</RooflineProvider>
        </WalletModalProvider>
      </WalletProvider>
    </ConnectionProvider>
  );
}
