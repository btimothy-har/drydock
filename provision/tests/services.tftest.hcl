# What the private apps ask of Tailscale, with every provider mocked: nothing here reaches an account.

mock_provider "vultr" {
  mock_data "vultr_vpc" {
    defaults = { id = "network-id" }
  }
  mock_data "vultr_os" {
    defaults = { id = 1 }
  }
}

mock_provider "tailscale" {
  mock_resource "tailscale_tailnet_key" {
    defaults = { key = "tskey-auth-EXAMPLE" }
  }
}

mock_provider "cloudflare" {}

variables {
  state_passphrase      = "a-passphrase-of-16+"
  server_name           = "orchard"
  region                = "example-region"
  plan                  = "example-plan"
  os_name               = "Example OS"
  network_description   = "example-network"
  admin_ssh_public_key  = "ssh-ed25519 AAAAexample admin@example"
  tailscale_tag         = "tag:example"
  tailscale_app_tag     = "tag:drydock-app"
  cloudflare_account_id = "example-account"
}

run "each_private_app_gets_a_tagged_service_named_by_its_private_name" {
  command = plan

  variables {
    apps = {
      tally = { port = 18001, private = "tally" }
      wiki  = { port = 18003, private = "wiki" }
    }
  }

  assert {
    condition     = length(tailscale_service.private) == 2
    error_message = "one Service per private app"
  }
  assert {
    condition     = tailscale_service.private["tally"].name == "svc:tally"
    error_message = "the Service is named svc:<private name>"
  }
  assert {
    condition     = tailscale_service.private["tally"].ports == toset(["tcp:443"])
    error_message = "the Service listens on tcp:443"
  }
  assert {
    condition     = tailscale_service.private["tally"].tags == toset(["tag:drydock-app"])
    error_message = "the Service carries the app tag"
  }
  assert {
    condition     = tailscale_service.private["tally"].comment == "drydock: orchard"
    error_message = "the comment names the server"
  }
}

run "apps_without_a_private_name_make_no_service" {
  command = plan

  variables {
    apps = {
      lantern = { port = 18002, public = "lantern.example.test", zone = "example.test" }
    }
  }

  assert {
    condition     = length(tailscale_service.private) == 0
    error_message = "a public-only app has no Service"
  }
}

run "no_apps_make_no_service" {
  command = plan

  assert {
    condition     = length(tailscale_service.private) == 0
    error_message = "the default apps hold no Service"
  }
}

run "a_private_app_without_the_app_tag_is_refused" {
  command = plan

  variables {
    apps              = { tally = { port = 18001, private = "tally" } }
    tailscale_app_tag = null
  }

  expect_failures = [tailscale_service.private]
}

run "a_private_name_used_twice_is_refused" {
  command = plan

  variables {
    apps = {
      tally  = { port = 18001, private = "tally" }
      tally2 = { port = 18003, private = "tally" }
    }
  }

  expect_failures = [var.apps]
}

run "an_uppercase_private_name_is_refused" {
  command = plan

  variables {
    apps = { tally = { port = 18001, private = "Tally" } }
  }

  expect_failures = [var.apps]
}

run "a_private_name_starting_with_a_digit_is_refused" {
  command = plan

  variables {
    apps = { tally = { port = 18001, private = "1tally" } }
  }

  expect_failures = [var.apps]
}

run "a_private_name_of_32_characters_is_refused" {
  command = plan

  variables {
    apps = { tally = { port = 18001, private = "abcdefghijklmnopqrstuvwxyzabcdef" } }
  }

  expect_failures = [var.apps]
}

run "a_private_name_of_31_characters_is_accepted" {
  command = plan

  variables {
    apps = { tally = { port = 18001, private = "abcdefghijklmnopqrstuvwxyzabcde" } }
  }

  assert {
    condition     = length(tailscale_service.private) == 1
    error_message = "31 characters are allowed"
  }
}

run "an_app_tag_without_the_tag_prefix_is_refused" {
  command = plan

  variables {
    tailscale_app_tag = "drydock-app"
  }

  expect_failures = [var.tailscale_app_tag]
}
