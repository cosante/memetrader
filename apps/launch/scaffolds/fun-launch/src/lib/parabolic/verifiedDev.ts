import { Connection, PublicKey } from '@solana/web3.js';

/**
 * Parabolic's dev-pool program (programs/dev-pool). `verify_dev` writes one
 * `VerifiedDev` account per dev wallet at PDA ["verified", dev]; launching is
 * allowed only while that record is live. The chain is the source of truth:
 * this module only reads and decodes it.
 */
export const DEV_POOL_PROGRAM_ID = new PublicKey(
  process.env.NEXT_PUBLIC_DEV_POOL_PROGRAM_ID ?? 'Eq1f6F7aKvUci5fzQtwXMLCUrV194XeT4ubvdEUXsMg7'
);

// 8 discriminator + dev 32 + score 2 + verified_at 8 + expires_at 8 + revoked 1
// + evidence_hash 32 + bump 1 (programs/dev-pool/src/state.rs VerifiedDev::SPACE).
const VERIFIED_DEV_SPACE = 92;
// Config: 8 + 3 pubkeys + ecosystem_bps u16, then min_verified_score u16.
const CONFIG_MIN_SCORE_OFFSET = 8 + 32 * 3 + 2;

export type VerifiedDev = {
  dev: string;
  score: number;
  verifiedAt: number;
  expiresAt: number;
  revoked: boolean;
  evidenceHash: string;
};

export type DevStatus =
  | { state: 'verified'; record: VerifiedDev; account: string }
  | { state: 'expired' | 'revoked' | 'below_min_score'; record: VerifiedDev; account: string }
  | { state: 'unverified'; account: string };

export function verifiedDevPda(dev: PublicKey, programId = DEV_POOL_PROGRAM_ID): PublicKey {
  return PublicKey.findProgramAddressSync([Buffer.from('verified'), dev.toBuffer()], programId)[0];
}

export function configPda(programId = DEV_POOL_PROGRAM_ID): PublicKey {
  return PublicKey.findProgramAddressSync([Buffer.from('config')], programId)[0];
}

export function decodeVerifiedDev(data: Buffer): VerifiedDev | null {
  if (data.length < VERIFIED_DEV_SPACE) return null;
  let o = 8;
  const dev = new PublicKey(data.subarray(o, o + 32)).toBase58();
  o += 32;
  const score = data.readUInt16LE(o);
  o += 2;
  const verifiedAt = Number(data.readBigInt64LE(o));
  o += 8;
  const expiresAt = Number(data.readBigInt64LE(o));
  o += 8;
  const revoked = data[o] === 1;
  o += 1;
  const evidenceHash = data.subarray(o, o + 32).toString('hex');
  return { dev, score, verifiedAt, expiresAt, revoked, evidenceHash };
}

/** The one launch rule, same order as the program: revoked, expired, score. */
export function classify(
  record: VerifiedDev,
  nowSec: number,
  minScore: number
): DevStatus['state'] {
  if (record.revoked) return 'revoked';
  if (record.expiresAt <= nowSec) return 'expired';
  if (record.score < minScore) return 'below_min_score';
  return 'verified';
}

export async function fetchDevStatus(connection: Connection, wallet: PublicKey): Promise<DevStatus> {
  const pda = verifiedDevPda(wallet);
  const [devInfo, configInfo] = await connection.getMultipleAccountsInfo([pda, configPda()]);
  const account = pda.toBase58();
  if (!devInfo || !devInfo.owner.equals(DEV_POOL_PROGRAM_ID)) {
    return { state: 'unverified', account };
  }
  const record = decodeVerifiedDev(Buffer.from(devInfo.data));
  if (!record || record.dev !== wallet.toBase58()) return { state: 'unverified', account };
  const minScore =
    configInfo && configInfo.data.length >= CONFIG_MIN_SCORE_OFFSET + 2
      ? Buffer.from(configInfo.data).readUInt16LE(CONFIG_MIN_SCORE_OFFSET)
      : 0;
  const state = classify(record, Math.floor(Date.now() / 1000), minScore);
  return state === 'verified'
    ? { state, record, account }
    : { state, record, account };
}

export function parseWallet(raw: unknown): PublicKey | null {
  if (typeof raw !== 'string' || raw.length < 32 || raw.length > 44) return null;
  try {
    return new PublicKey(raw);
  } catch {
    return null;
  }
}
