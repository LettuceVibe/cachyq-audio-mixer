<script lang="ts">
  /** A rotary control (chapter 50 §4.7). Stub until B4: shows its value only. */
  interface Props {
    label: string;
    min: number;
    max: number;
    value: number;
    defaultValue: number;
    fmt?: (v: number) => string;
    onchange: (v: number) => void;
  }
  let { label, min, max, value, defaultValue, fmt, onchange }: Props = $props();
</script>

<div
  class="knob"
  role="slider"
  aria-label={label}
  aria-valuemin={min}
  aria-valuemax={max}
  aria-valuenow={value}
  tabindex="0"
  ondblclick={() => onchange(defaultValue)}
>
  {fmt ? fmt(value) : value}
</div>
