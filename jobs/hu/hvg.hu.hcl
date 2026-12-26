job "hvg.hu" {
  title      = "HVG"
  lang       = "hu"
  enabled    = false
  schedule   = "1 18 * * *"
  domains    = ["hvg.hu"]
  start_urls = ["https://hvg.hu/frisshirek"]

  rule {
    id            = "articles"
    hosts         = ["hvg.hu"]
    allow         = ["^/[a-z0-9]+/\\d{8}_[^/?#]+$"]
    deny          = ["^/(?:brandchannel|brandcontent|360|hetilap)/"]
    content_types = ["html"]
    extractors    = ["article", "comment"]
  }

  rule {
    id            = "sections"
    hosts         = ["hvg.hu"]
    allow         = ["^/(?:frisshirek|itthon|vilag|gazdasag|tudomany|kultura|elet|sport|tech)$"]
    content_types = ["html"]
  }

  rule {
    id = "profile"
    allow = [
      "^/(author|authors|people|staff|profile|profiles|journalist|journalists|reporter|reporters|columnist|columnists|team|autor|autora|autores|auteur|auteurs|autore|autori|autoren|yazar|yazarlar|penulis|skribent|forfatter)/[^/?#]+/?$",
    ]
    content_types = ["html"]
    follow        = false
    extractor     = "person"
  }

  extractor "article" {
    extends = "article"

    prop "title" {
      selector {
        kind     = "css"
        value    = "h1.title"
        priority = 3
      }
      selector {
        kind     = "jsonld"
        value    = "$..headline"
        priority = 2
      }
      selector {
        kind     = "attr"
        value    = "meta[property='og:title']@content"
        priority = 1
      }
    }

    prop "description" {
      selector {
        kind     = "css"
        value    = "p.lead"
        priority = 3
      }
      selector {
        kind     = "attr"
        value    = "meta[property='og:description']@content"
        priority = 2
      }
      selector {
        kind     = "attr"
        value    = "meta[name='description']@content"
        priority = 1
      }
    }

    prop "body" {
      type = "list(string)"
      selector {
        kind     = "css"
        value    = "#free-body > p"
        priority = 3
      }
      selector {
        kind     = "css"
        value    = "#artBody .content-body p"
        priority = 2
      }
      selector {
        kind     = "css"
        value    = "article p"
        priority = 1
      }
    }

    prop "authors" {
      type = "list(string)"
      selector {
        kind     = "jsonld"
        value    = "$..author..name"
        priority = 3
      }
      selector {
        kind     = "attr"
        value    = "meta[property='ga4_author']@content"
        priority = 2
      }
      selector {
        kind     = "attr"
        value    = "meta[name='author']@content"
        priority = 1
      }
    }

    prop "published" {
      type = "date"
      selector {
        kind     = "attr"
        value    = "meta[property='article:published_time']@content"
        priority = 2
        transform "date" {
        }
      }
      selector {
        kind     = "jsonld"
        value    = "$..datePublished"
        priority = 1
        transform "date" {
        }
      }
    }

    prop "modified" {
      type = "date"
      selector {
        kind     = "attr"
        value    = "meta[property='article:modified_time']@content"
        priority = 2
        transform "date" {
        }
      }
      selector {
        kind     = "jsonld"
        value    = "$..dateModified"
        priority = 1
        transform "date" {
        }
      }
    }
  }

  settings {
    page_limit  = 200
    depth_limit = 2
    delay       = "2s"
    per_host    = 1
  }
}
