# The euro's daily reference rates, from the European Central Bank.
job "dev-rates" {
  title      = "Exchange rates for development"
  topics     = ["economy, business and finance"]
  domains    = ["www.ecb.europa.eu"]
  start_urls = ["https://www.ecb.europa.eu/stats/eurofxref/eurofxref-daily.xml"]

  rule {
    id            = "rates"
    allow         = ["^/stats/eurofxref/eurofxref-daily\\.xml$"]
    content_types = ["xml"]
    extractor     = "price"
  }

  extractor "price" {
    item_type = "price"
    unique    = ["symbol", "date"]
    root {
      many = true
      selector {
        kind  = "xpath"
        value = "//*[local-name()='Cube'][@currency]"
      }
    }

    selector {
      prop  = "symbol"
      kind  = "xpath"
      value = "@currency"
      transform "replace" {
        pattern = "^"
        with    = "EUR"
      }
    }

    selector {
      prop  = "currency"
      kind  = "xpath"
      value = "@currency"
    }

    selector {
      prop  = "price"
      kind  = "xpath"
      value = "@rate"
    }

    selector {
      prop  = "date"
      kind  = "xpath"
      value = "../@time"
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
