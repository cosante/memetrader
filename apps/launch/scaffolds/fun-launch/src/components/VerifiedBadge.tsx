import { useQuery } from '@tanstack/react-query';
import ky from 'ky';
import type { DevStatus } from '@/lib/parabolic/verifiedDev';

const LABEL: Record<DevStatus['state'], string> = {
  verified: 'Verified dev',
  expired: 'Verification expired',
  revoked: 'Dev flagged',
  below_min_score: 'Not verified',
  unverified: 'Not verified',
};

export function useDevStatus(dev: string | undefined) {
  return useQuery({
    queryKey: ['parabolic', 'dev', dev],
    queryFn: () => ky.get(`/api/dev/${dev}`).json<DevStatus>(),
    enabled: !!dev,
    staleTime: 60_000,
  });
}

/** Proof badge: every state links to the on-chain record it was read from. */
export function VerifiedBadge({ dev, compact = false }: { dev?: string; compact?: boolean }) {
  const { data } = useDevStatus(dev);
  if (!dev || !data) return null;
  const ok = data.state === 'verified';
  const flagged = data.state === 'revoked';
  const tone = ok
    ? 'border-emerald-500/40 text-emerald-400'
    : flagged
      ? 'border-red-500/50 text-red-400'
      : 'border-neutral-600 text-neutral-400';
  return (
    <a
      href={`https://solscan.io/account/${data.account}`}
      target="_blank"
      rel="noreferrer"
      onClick={(e) => e.stopPropagation()}
      title={ok && 'record' in data ? `Score ${data.record.score}` : LABEL[data.state]}
      className={`inline-flex items-center gap-1 rounded-full border px-1.5 text-[10px] leading-4 ${tone}`}
    >
      <span className={`iconify ${ok ? 'ph--seal-check-fill' : flagged ? 'ph--warning-fill' : 'ph--seal-question'}`} />
      {!compact && LABEL[data.state]}
    </a>
  );
}
