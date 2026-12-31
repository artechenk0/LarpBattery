// shadcn/ui Switch, using the Radix primitive with Windows sizing and theme tokens.
import * as SwitchPrimitive from "@radix-ui/react-switch";
import type { ComponentProps } from "react";

export function Switch(props: ComponentProps<typeof SwitchPrimitive.Root>) {
  return (
    <SwitchPrimitive.Root
      {...props}
      data-slot="switch"
      className="switch relative inline-flex shrink-0 items-center rounded-full transition-colors duration-150"
    >
      <SwitchPrimitive.Thumb
        data-slot="switch-thumb"
        className="pointer-events-none block rounded-full transition-transform duration-150"
      />
    </SwitchPrimitive.Root>
  );
}
