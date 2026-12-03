<script lang="ts">
  // Docker web app only (VITE_WEB=1): the image's own version, the newest
  // upstream release, and whether this build is behind it. Answered by
  // crates/web-server (/api/info and /api/upstream).
  import { onMount } from "svelte";

  interface Upstream {
    latest: string | null;
    update_available: boolean;
    url: string | null;
  }

  let webVersion = $state<string | null>(null);
  let auth = $state(false);
  let upstream = $state<Upstream | null>(null);
  let failed = $state(false);

  /// Release images carry a plain X.Y.Z; others ("edge-abc1234", "dev") as is.
  const label = (v: string) => (/^\d+\.\d+\.\d+$/.test(v) ? `v${v}` : v);

  onMount(() => {
    fetch("/api/info")
      .then((r) => r.json())
      .then((info: { image_version?: string; auth?: boolean }) => {
        webVersion = info.image_version ?? null;
        auth = info.auth === true;
      })
      .catch(() => {});
    fetch("/api/upstream")
      .then((r) => r.json())
      .then((u: Upstream) => {
        upstream = u;
        failed = !u.latest;
      })
      .catch(() => (failed = true));
  });
</script>

<span class="web-versions">
  {#if webVersion}
    <span class="label">Web Version</span>
    <span class="value">{label(webVersion)}</span>
  {/if}
  <span class="label">Upstream Version</span>
  {#if upstream?.latest}
    <span class="value">v{upstream.latest}</span>
    {#if upstream.update_available}
      <a class="status update" href={upstream.url} target="_blank" rel="noopener">Update Available!</a>
    {:else}
      <span class="status current">Up to Date</span>
    {/if}
  {:else if failed}
    <span class="value" title="Couldn't reach GitHub to check">unknown</span>
  {:else}
    <span class="value">…</span>
  {/if}
  {#if auth}
    <form class="signout" method="post" action="/logout">
      <button type="submit">Sign out</button>
    </form>
  {/if}
</span>

<style>
  /* Part of the header's brand row on wide screens; its own row on phones
     (web-mobile.css). */
  .web-versions {
    display: contents;
  }
  .label {
    font-size: 1.05rem;
  }
  .value {
    color: var(--fg-muted);
    font-weight: 500;
    font-size: 0.9rem;
    font-family: var(--mono);
  }
  .status {
    font-size: 1rem;
  }
  .update {
    color: #ff9500;
    text-decoration: none;
  }
  .update:hover {
    text-decoration: underline;
  }
  .current {
    color: #1e9b2e;
  }
  .signout button {
    font-size: 0.85rem;
    font-weight: 500;
    padding: 0.2rem 0.6rem;
  }
  :global(:root[data-theme="light"]) .update {
    color: #c25e00;
  }
  :global(:root[data-theme="light"]) .current {
    color: #137a20;
  }
</style>
