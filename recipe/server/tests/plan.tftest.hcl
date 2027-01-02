# What a plan would create, with every provider mocked: nothing here reaches an account.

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

variables {
  server_name          = "example-server"
  region               = "example-region"
  plan                 = "example-plan"
  os_name              = "Example OS"
  network_description  = "example-network"
  admin_ssh_public_key = "ssh-ed25519 AAAAexample admin@example"
  tailscale_tag        = "tag:example"
}

run "the_server_is_private_only_on_the_existing_network_with_backups_off" {
  command = plan

  assert {
    condition     = vultr_instance.server.vpc_only == true
    error_message = "the instance must have no public IP"
  }
  assert {
    condition     = vultr_instance.server.vpc_ids == toset(["network-id"])
    error_message = "the instance must join the existing network"
  }
  assert {
    condition     = vultr_instance.server.enable_ipv6 == false
    error_message = "the instance must have no public IPv6: the firewall has no IPv6 rules"
  }
  assert {
    condition     = vultr_instance.server.backups == "disabled" && length(vultr_instance.server.backups_schedule) == 0
    error_message = "backups must be off unless a schedule is given"
  }
}

run "a_backup_schedule_turns_backups_on" {
  command = plan

  variables {
    backups_schedule = { type = "daily", hour = 3 }
  }

  assert {
    condition     = vultr_instance.server.backups == "enabled" && vultr_instance.server.backups_schedule[0].type == "daily"
    error_message = "a schedule must enable backups with that schedule"
  }
}

run "the_auth_key_is_one_use_pre_authorized_tagged_and_short_lived" {
  command = plan

  assert {
    condition     = tailscale_tailnet_key.join.reusable == false && tailscale_tailnet_key.join.preauthorized == true && tailscale_tailnet_key.join.ephemeral == false
    error_message = "the key must be one use and pre-authorized"
  }
  assert {
    condition     = tailscale_tailnet_key.join.tags == toset(["tag:example"])
    error_message = "the key must carry the given tag and no other"
  }
  assert {
    condition     = tailscale_tailnet_key.join.expiry == 3600
    error_message = "the key must expire within an hour"
  }
}

run "the_instance_boots_with_the_key" {
  command = plan

  assert {
    condition     = strcontains(vultr_instance.server.user_data, "tskey-auth-EXAMPLE")
    error_message = "the instance must boot with the key"
  }
}

run "a_server_name_of_31_characters_is_accepted" {
  command = plan

  variables {
    server_name = "a123456789012345678901234567890"
  }
}

run "a_private_key_is_refused_for_the_admin_public_key" {
  command = plan

  variables {
    admin_ssh_public_key = "-----BEGIN OPENSSH PRIVATE KEY-----\nb3BlbnNzaA==\n-----END OPENSSH PRIVATE KEY-----"
  }

  expect_failures = [var.admin_ssh_public_key]
}

run "a_server_name_of_32_characters_is_refused" {
  command = plan

  variables {
    server_name = "a1234567890123456789012345678901"
  }

  expect_failures = [var.server_name]
}

run "the_network_is_the_one_of_the_description_in_the_servers_own_region" {
  command = plan

  assert {
    condition = jsonencode({ for f in data.vultr_vpc.network.filter : f.name => f.values }) == jsonencode({
      description = ["example-network"]
      region      = ["example-region"]
    })
    error_message = "the network must be looked up by description and by the server's region"
  }
}

# What a plan of a server that exists does with this lookup takes the real provider, which a
# mocked one cannot show: lookup/run.sh.
run "with_no_word_of_the_regions_the_network_is_looked_up_by_description_alone" {
  command = plan

  variables {
    network_by_region = false
  }

  assert {
    condition     = [for f in data.vultr_vpc.network.filter : f.name] == ["description"]
    error_message = "no network would match a region filter"
  }
}
