variable "tailscale_app_tag" {
  description = "Tailscale tag the apps' Services carry, for example tag:name; null (the default) is for a server with no private app."
  type        = string
  default     = null

  validation {
    condition     = var.tailscale_app_tag == null || startswith(var.tailscale_app_tag, "tag:")
    error_message = "The Tailscale app tag must start with \"tag:\"."
  }
}

locals {
  private = { for app in var.apps : app.private => app if app.private != null }
}

# The provider cannot approve a Service's host: the owner approves it by hand in Tailscale's console.
resource "tailscale_service" "private" {
  for_each = local.private

  name    = "svc:${each.key}"
  ports   = ["tcp:443"]
  tags    = [var.tailscale_app_tag]
  comment = "drydock: ${var.server_name}"

  lifecycle {
    precondition {
      condition     = var.tailscale_app_tag != null
      error_message = "A private app needs the Tailscale app tag (tailscale_app_tag)."
    }
  }
}
