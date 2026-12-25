# US Treasury par yields by maturity, one record a day, in percent.
job "dev-yields" {
  title      = "Treasury yields for development"
  topics     = ["economy, business and finance"]
  domains    = ["home.treasury.gov"]
  start_urls = ["https://home.treasury.gov/resource-center/data-chart-center/interest-rates/pages/xml?data=daily_treasury_yield_curve&field_tdr_date_value=2026"]

  rule {
    id            = "yields"
    allow         = ["^/resource-center/data-chart-center/interest-rates/pages/xml\\?"]
    content_types = ["xml"]
    follow        = false
    extractor     = "yield"
  }

  extractor "yield" {
    unique = ["date"]
    root {
      many = true
      selector {
        kind  = "xpath"
        value = "//*[local-name()='properties']"
      }
    }

    prop "date" {
      type     = "date"
      required = true
      selector {
        kind  = "xpath"
        value = "*[local-name()='NEW_DATE']"
      }
    }

    prop "month_1" {
      type = "number"
      selector {
        kind  = "xpath"
        value = "*[local-name()='BC_1MONTH']"
      }
    }

    prop "month_3" {
      type = "number"
      selector {
        kind  = "xpath"
        value = "*[local-name()='BC_3MONTH']"
      }
    }

    prop "month_6" {
      type = "number"
      selector {
        kind  = "xpath"
        value = "*[local-name()='BC_6MONTH']"
      }
    }

    prop "year_1" {
      type = "number"
      selector {
        kind  = "xpath"
        value = "*[local-name()='BC_1YEAR']"
      }
    }

    prop "year_2" {
      type = "number"
      selector {
        kind  = "xpath"
        value = "*[local-name()='BC_2YEAR']"
      }
    }

    prop "year_5" {
      type = "number"
      selector {
        kind  = "xpath"
        value = "*[local-name()='BC_5YEAR']"
      }
    }

    prop "year_10" {
      type = "number"
      selector {
        kind  = "xpath"
        value = "*[local-name()='BC_10YEAR']"
      }
    }

    prop "year_30" {
      type = "number"
      selector {
        kind  = "xpath"
        value = "*[local-name()='BC_30YEAR']"
      }
    }
  }

  settings {
    page_limit  = 1
    depth_limit = 0
    delay       = "2s"
    per_host    = 1
    learn       = false
  }
}
