<script lang="ts">
  import { getVersion } from '@tauri-apps/api/app';
  import { isTauri } from '@tauri-apps/api/core';
  import { openUrl } from '@tauri-apps/plugin-opener';
  import { onMount } from 'svelte';

  const supportLinks = [
    { name: 'PayPal', url: 'https://www.paypal.com/paypalme/benkuper', icon: 'M15.607 4.653H8.941L6.645 19.251H1.82L4.862 0h7.995c3.754 0 6.375 2.294 6.473 5.513-.648-.478-2.105-.86-3.722-.86m6.57 5.546c0 3.41-3.01 6.853-6.958 6.853h-2.493L11.595 24H6.74l1.845-11.538h3.592c4.208 0 7.346-3.634 7.153-6.949a5.24 5.24 0 0 1 2.848 4.686M9.653 5.546h6.408c.907 0 1.942.222 2.363.541-.195 2.741-2.655 5.483-6.441 5.483H8.714Z' },
    { name: 'Patreon', url: 'https://www.patreon.com/benkuper', icon: 'M22.957 7.21c-.004-3.064-2.391-5.576-5.191-6.482-3.478-1.125-8.064-.962-11.384.604C2.357 3.231 1.093 7.391 1.046 11.54c-.039 3.411.302 12.396 5.369 12.46 3.765.047 4.326-4.804 6.068-7.141 1.24-1.662 2.836-2.132 4.801-2.618 3.376-.836 5.678-3.501 5.673-7.031Z' },
    { name: 'GitHub Sponsors', url: 'https://github.com/sponsors/benkuper', icon: 'M12 21s-9-5.5-9-11.5a4.75 4.75 0 0 1 9-2 4.75 4.75 0 0 1 9 2c0 6-9 11.5-9 11.5Z', outline: true },
  ];

  let version = $state('');
  let linkError = $state('');

  onMount(() => {
    if (isTauri()) {
      void getVersion().then((value) => { version = value; }).catch((reason) => {
        console.warn('Could not read the installed launcher version.', reason);
      });
    }
  });

  async function openSupportLink(event: MouseEvent, link: (typeof supportLinks)[number]) {
    if (!isTauri()) return;
    event.preventDefault();
    linkError = '';
    try {
      await openUrl(link.url);
    } catch (reason) {
      linkError = `Could not open ${link.name}.`;
      console.warn(linkError, reason);
    }
  }
</script>

<header class="launcher-header">
  <div class="launcher-brand">
    <h1>Golden Launcher</h1>
    {#if version}<p>v{version}</p>{/if}
  </div>
  <nav class="launcher-support" aria-label="Donations and sponsorship">
    <p>Want to help?</p>
    <div class="support-links">
      {#each supportLinks as link (link.name)}
        <a href={link.url} target="_blank" rel="noopener noreferrer" onclick={(event) => openSupportLink(event, link)}>
          <svg viewBox="0 0 24 24" aria-hidden="true" fill={link.outline ? 'none' : 'currentColor'}>
            <path d={link.icon} stroke={link.outline ? 'currentColor' : undefined} stroke-width="2" stroke-linejoin="round" />
          </svg>
          {link.name}
        </a>
      {/each}
    </div>
    {#if linkError}<p class="support-error" role="alert">{linkError}</p>{/if}
  </nav>
</header>

<style>
  .launcher-header {
    display: flex;
    flex-wrap: wrap;
    justify-content: space-between;
    align-items: flex-start;
    gap: 12px 20px;
    width: 100%;
    padding: 4px clamp(4px, 1vw, 12px) 12px;
  }

  .launcher-brand h1 {
    margin: 0;
    color: #d7d7d7;
    font-size: 1.35rem;
    font-weight: 700;
    line-height: 1.1;
  }

  .launcher-brand p, .launcher-support p {
    margin: 4px 0 0;
    color: #a4a4a4;
    font-size: .88rem;
    line-height: 1.2;
  }

  .launcher-brand p { font-variant-numeric: tabular-nums; }

  .launcher-support {
    display: grid;
    justify-items: end;
    gap: 6px;
    margin-inline-start: auto;
  }

  .launcher-support p { margin: 0; }

  .support-links {
    display: flex;
    flex-wrap: wrap;
    justify-content: end;
    gap: 6px;
  }

  .support-links a {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    min-height: 30px;
    padding: 4px 8px;
    border: 1px solid var(--line);
    border-radius: var(--corner);
    background: #171717;
    color: #d7d7d7;
    font-size: .88rem;
    font-weight: 600;
    line-height: 1.15;
    text-decoration: none;
    white-space: nowrap;
  }

  .support-links a:hover { border-color: #858585; background: #252525; color: #fff; }
  .support-links svg { width: .9rem; height: .9rem; flex: none; }
  .launcher-support .support-error { color: #ededed; }
</style>
