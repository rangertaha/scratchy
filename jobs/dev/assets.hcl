# Companies, metals, funds and coins with their price and market value.
# The site's terms allow its data to be reproduced for editorial use, with credit.
job "dev-assets" {
  title      = "Financial assets for development"
  lang       = "en"
  topics     = ["economy, business and finance"]
  domains    = ["companiesmarketcap.com"]
  start_urls = ["https://companiesmarketcap.com/assets-by-market-cap/"]

  rule {
    id            = "ranking"
    allow         = ["^/assets-by-market-cap/$"]
    content_types = ["html"]
    extractor     = "asset"
  }

  rule {
    id            = "company"
    allow         = ["^/[a-z0-9-]+/marketcap/$"]
    content_types = ["html"]
    follow        = false
    extractor     = "company"
  }

  # One row of the ranking.
  extractor "asset" {
    item_type = "asset"
    unique    = ["symbol", "name"]
    root {
      many = true
      selector {
        kind  = "xpath"
        value = "//table//tr[td[contains(@class,'name-td')]]"
      }
    }

    selector {
      prop  = "name"
      kind  = "css"
      value = ".company-name"
    }

    selector {
      prop  = "symbol"
      kind  = "xpath"
      value = ".//div[@class='company-code']/text()"
      transform "trim" {}
    }

    selector {
      prop  = "class"
      kind  = "attr"
      value = "class"
      then {
        kind  = "regex"
        value = "^(precious-metals|etf|crypto)"
      }
    }

    selector {
      prop  = "rank"
      kind  = "attr"
      value = ".rank-td@data-sort"
    }

    selector {
      prop  = "price"
      kind  = "css"
      value = ".price-td .price"
      then {
        kind  = "regex"
        value = "[\\d.,]+"
      }
      transform "number" {
        thousands = ","
      }
    }

    selector {
      prop  = "currency"
      kind  = "css"
      value = ".price-td .price"
      then {
        kind  = "regex"
        value = "^\\$"
      }
      transform "replace" {
        pattern = "^\\$$"
        with    = "USD"
      }
    }

    selector {
      prop  = "change_1d"
      kind  = "css"
      value = ".price-1d"
      then {
        kind  = "regex"
        value = "-?[\\d.,]+"
      }
      transform "number" {
        thousands = ","
      }
    }

    selector {
      prop  = "market_cap"
      kind  = "xpath"
      value = "td[contains(@class,'name-td')]/following-sibling::td[1]/@data-sort"
    }

    selector {
      prop  = "url"
      kind  = "attr"
      value = ".name-div a@href"
      transform "absolute_url" {}
    }
  }

  # A company's own page.
  extractor "company" {
    item_type = "asset"
    unique    = ["symbol"]
    selector {
      prop     = "name"
      kind     = "jsonld"
      value    = "$[?@['@type']=='Corporation'].name"
      priority = 1
    }

    selector {
      prop  = "name"
      kind  = "css"
      value = ".company-title-container .company-name"
    }

    selector {
      prop     = "symbol"
      kind     = "jsonld"
      value    = "$[?@['@type']=='Corporation'].tickerSymbol"
      priority = 1
    }

    selector {
      prop  = "symbol"
      kind  = "css"
      value = ".company-title-container .company-code"
    }

    selector {
      prop  = "description"
      kind  = "css"
      value = ".company-description-text"
      transform "sanitize" {}
    }

    selector {
      prop  = "country"
      kind  = "xpath"
      value = "//div[@class='info-box'][div[@class='line2']='Country']/div[@class='line1']"
      then {
        kind  = "regex"
        value = "[\\p{L}][\\p{L} .'-]+"
      }
    }

    selector {
      prop  = "price"
      kind  = "xpath"
      value = "//div[@class='info-box'][div[@class='line2']='Share price']/div[@class='line1']"
      then {
        kind  = "regex"
        value = "[\\d.,]+"
      }
      transform "number" {
        thousands = ","
      }
    }

    selector {
      prop  = "change_1d"
      kind  = "xpath"
      value = "//div[@class='info-box'][div[@class='line2']='Change (1 day)']/div[@class='line1']"
      then {
        kind  = "regex"
        value = "-?[\\d.,]+"
      }
      transform "number" {
        thousands = ","
      }
    }

    selector {
      prop  = "change_1y"
      kind  = "xpath"
      value = "//div[@class='info-box'][div[@class='line2']='Change (1 year)']/div[@class='line1']"
      then {
        kind  = "regex"
        value = "-?[\\d.,]+"
      }
      transform "number" {
        thousands = ","
      }
    }

    selector {
      prop  = "sectors"
      kind  = "css"
      value = ".categories-box a"
      then {
        kind  = "regex"
        value = "[\\p{L}].*"
      }
    }
  }

  settings {
    page_limit  = 10
    depth_limit = 1
    delay       = "2s"
    per_host    = 1
    learn       = false
  }
}
