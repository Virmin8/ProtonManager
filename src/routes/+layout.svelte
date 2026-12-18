<script lang="ts">
  import "@fontsource-variable/geist";
  import "@fontsource-variable/geist-mono";
  import "../app.css";
  import { onMount } from "svelte";
  import { theme } from "$lib/theme.svelte";
  import { api } from "$lib/api";
  import SelectMenu from "$lib/SelectMenu.svelte";
  let { children } = $props();

  theme.apply();
  // screenshots: PM_THEME="flat:dark" shows a theme without saving it; "flat:dark:menu" also opens the first dropdown
  onMount(() =>
    void api.startTheme().then((t) => {
      if (!t) return;
      theme.useFixed(t);
      if (t.endsWith(":menu")) setTimeout(() => document.querySelector("main select")?.dispatchEvent(new MouseEvent("mousedown", { bubbles: true, button: 0 })), 4000);
    }).catch(() => {}),
  );
</script>

{@render children()}
<SelectMenu />
