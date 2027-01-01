import { Component, type ReactNode } from "react";
import { Button, Message } from "../ui/index.tsx";

/** Shows a way out instead of an empty window when a screen fails. */
export class ErrorBoundary extends Component<{ children: ReactNode }, { error: Error | null }> {
  override state = { error: null as Error | null };

  static getDerivedStateFromError(error: Error) {
    return { error };
  }

  override render() {
    const { error } = this.state;
    if (!error) return this.props.children;
    return (
      <Message alert title="LKdiag could not show this screen" action={<Button onClick={() => this.setState({ error: null })}>Try again</Button>}>
        {error.message}
      </Message>
    );
  }
}
