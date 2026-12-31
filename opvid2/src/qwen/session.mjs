// Embedded in the Rust executable. Adapter for the pinned Qwen Code 0.34.0
// distribution. Only the vendor's own subscription flow touches OAuth endpoints.
import { pathToFileURL } from 'node:url';
const [dir, mode] = process.argv.slice(1);
const load = id => import(pathToFileURL(dir + '/chunks/chunk-' + id + '.js'));
try {
  if (Number(process.versions.node.split('.')[0]) < 22) process.exit(21);
  const { QwenSubscriptionSession } = await load('3CNN4IAW');
  const session = new QwenSubscriptionSession();
  if (mode === 'login') {
    const { getQwenSubscriptionAuthorizationUrl } = await load('LNYY7GOJ');
    const { openBrowserSecurely } = await load('3CYENMFV');
    const info = await session.signIn(device => {
      const url = new URL(getQwenSubscriptionAuthorizationUrl(device.user_code, 'cli'));
      if (url.origin !== 'https://chat.qwen.ai' || url.pathname !== '/authorize') process.exit(22);
      openBrowserSecurely(url.href).catch(() => process.exit(22));
    });
    if (!['plus', 'pro'].includes(info.member_type.toLowerCase())) process.exit(23);
  }
  if (!session.isSignedIn()) process.exit(24);
  const catalog = await session.getModels(undefined, '0.34.0');
  if (catalog.cached) process.exit(25);
  process.stdout.write(JSON.stringify(catalog.models));
} catch {
  // Never forward CLI diagnostics, device codes or server response bodies.
  process.exit(26);
}
