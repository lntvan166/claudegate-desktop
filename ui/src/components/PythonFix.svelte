<script lang="ts">
  import { platformOf, pythonFix } from "../lib/capture";

  /** The python-missing next step (rail, review notice, chip popover): one copy of the words and the command. */
  const fix = pythonFix(platformOf(typeof navigator === "undefined" ? "" : navigator.platform));
</script>

<p class="fix-text">{fix.text}</p>
{#if fix.command}<code class="cmd" data-python-fix>{fix.command}</code>{/if}

<style>
  .fix-text {
    margin: 0;
    line-height: 1.5;
  }
  .cmd {
    display: block;
    justify-self: start;
    max-width: 100%;
    padding: 4px 8px;
    border-radius: var(--radius-chip);
    background: var(--surface);
    border: 1px solid var(--border);
    font-family: var(--font-mono);
    font-size: var(--fs-small);
    color: var(--text);
    user-select: text;
    -webkit-user-select: text;
    overflow-wrap: anywhere;
  }
</style>
