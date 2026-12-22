# What a plan or an apply would do for a volume, with the provider mocked: nothing here reaches an
# account.

mock_provider "vultr" {}

variables {
  label   = "example-data"
  region  = "example-region"
  size_gb = 40
  kind    = "performance"
}

run "a_performance_volume_is_high_perf_and_live" {
  command = plan

  assert {
    condition     = vultr_block_storage.volume.block_type == "high_perf"
    error_message = "performance must be the provider's high_perf"
  }
  assert {
    condition     = vultr_block_storage.volume.live == true
    error_message = "a volume must attach to a running server with no restart"
  }
}

run "a_standard_volume_is_the_providers_storage_type" {
  command = plan

  variables {
    kind = "standard"
  }

  assert {
    condition     = vultr_block_storage.volume.block_type == "storage_opt"
    error_message = "standard must be the provider's storage_opt"
  }
}

run "a_volume_given_a_server_is_attached_to_it" {
  command = plan

  variables {
    attached_to = "example-instance"
  }

  assert {
    condition     = vultr_block_storage.volume.attached_to_instance == "example-instance"
    error_message = "the volume must be attached to the instance it was given"
  }
  assert {
    condition     = length(data.vultr_instance.target) == 1
    error_message = "an attach must look up the instance it is for, so a plan fails when it is gone"
  }
}

run "a_volume_given_no_server_looks_up_no_instance" {
  command = plan

  assert {
    condition     = length(data.vultr_instance.target) == 0
    error_message = "a plan that attaches nothing must not depend on any instance"
  }
}

run "a_kind_other_than_performance_or_standard_is_refused" {
  command = plan

  variables {
    kind = "high_perf"
  }

  expect_failures = [var.kind]
}

run "a_label_that_is_not_a_volume_name_is_refused" {
  command = plan

  variables {
    label = "9data"
  }

  expect_failures = [var.label]
}

# Region and kind force a new volume, and a refresh reads them back from Vultr: a volume that was
# made must never plan to be replaced because the variables say otherwise: this run makes the
# volume, the next one plans with other variables.
run "a_volume_is_made" {
  command = apply

  assert {
    condition     = output.region == "example-region" && output.kind == "performance" && output.size_gb == 40
    error_message = "the outputs must give back the volume's region, kind word and size"
  }
}

run "the_region_and_block_type_of_a_volume_that_exists_are_kept" {
  command = plan

  variables {
    region = "other-region"
    kind   = "standard"
  }

  assert {
    condition     = vultr_block_storage.volume.region == "example-region" && vultr_block_storage.volume.block_type == "high_perf"
    error_message = "a volume's region and block type must be kept as made"
  }
}
