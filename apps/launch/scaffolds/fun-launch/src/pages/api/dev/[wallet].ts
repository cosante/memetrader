import type { NextApiRequest, NextApiResponse } from 'next';
import { Connection } from '@solana/web3.js';
import { fetchDevStatus, parseWallet } from '@/lib/parabolic/verifiedDev';

const RPC_URL = process.env.RPC_URL;

/** Read-only: a dev wallet's on-chain verification status. Cached 60s at the edge. */
export default async function handler(req: NextApiRequest, res: NextApiResponse) {
  if (req.method !== 'GET') return res.status(405).json({ error: 'Method not allowed' });
  const wallet = parseWallet(req.query.wallet);
  if (!wallet) return res.status(400).json({ error: 'Invalid wallet' });
  if (!RPC_URL) return res.status(503).json({ error: 'RPC not configured' });
  try {
    const status = await fetchDevStatus(new Connection(RPC_URL, 'confirmed'), wallet);
    res.setHeader('Cache-Control', 'public, s-maxage=60, stale-while-revalidate=300');
    return res.status(200).json(status);
  } catch (error) {
    console.error('dev status error', error);
    return res.status(502).json({ error: 'Could not read the chain' });
  }
}
