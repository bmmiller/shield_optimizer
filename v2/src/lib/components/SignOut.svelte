<script lang="ts">
  // Docker web app only (VITE_WEB=1): the header's sign-out button, shown when
  // the server requires a password. The icon is inline rather than from the
  // app's Material Symbols subset so upstream's icon font stays untouched.
  import { onMount } from "svelte";

  let auth = $state(false);

  onMount(() => {
    fetch("/api/info")
      .then((r) => r.json())
      .then((info: { auth?: boolean }) => (auth = info.auth === true))
      .catch(() => {});
  });
</script>

{#if auth}
  <form method="post" action="/logout">
    <button type="submit" class="signout" aria-label="Sign out" data-tip="Sign out" data-tip-side="bottom">
      <svg width="18" height="18" viewBox="0 -960 960 960" fill="currentColor" aria-hidden="true">
        <path
          d="M200-120q-33 0-56.5-23.5T120-200v-560q0-33 23.5-56.5T200-840h280v80H200v560h280v80H200Zm440-160-55-58 102-102H360v-80h327L585-622l55-58 200 200-200 200Z"
        />
      </svg>
    </button>
  </form>
{/if}

<style>
  form {
    display: contents;
  }
  /* Same chrome as the header's bug and settings buttons. */
  .signout {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    padding: 0.3rem;
    border: 1px solid var(--border);
    border-radius: var(--radius-md);
    background: var(--bg-button);
    color: var(--fg-secondary);
  }
  .signout:hover {
    color: var(--fg-primary);
    background: var(--bg-button-hover);
  }
</style>
