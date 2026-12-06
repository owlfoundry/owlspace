import { useEffect, useState } from "react";

import { createBrowserClient, type CapabilitiesResponse } from "./api/client";

const client = createBrowserClient();

export function App() {
  const [capabilities, setCapabilities] = useState<CapabilitiesResponse | null>(
    null,
  );

  useEffect(() => {
    let cancelled = false;
    void client.GET("/api/browser/v1/capabilities").then(({ data }) => {
      if (!cancelled && data !== undefined) {
        setCapabilities(data);
      }
    });
    return () => {
      cancelled = true;
    };
  }, []);

  return (
    <main>
      <h1>OwlSpace</h1>
      <p>
        Tenancy mode: {capabilities ? capabilities.tenancy_mode : "loading"}
      </p>
    </main>
  );
}
