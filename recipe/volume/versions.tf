# Exact provider version. Dependabot updates it here and in .terraform.lock.hcl.
terraform {
  required_version = ">= 1.8"

  required_providers {
    vultr = {
      source  = "vultr/vultr"
      version = "2.34.1"
    }
  }
}
