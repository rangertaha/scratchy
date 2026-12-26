job "cgtn.com" {
  title    = "CGTN"
  lang     = "en"
  schedule = "12 3 * * *"
  domains  = ["www.cgtn.com", "news.cgtn.com"]
  start_urls = [
    "https://www.cgtn.com/subscribe/rss/section/china.xml",
    "https://www.cgtn.com/subscribe/rss/section/world.xml",
    "https://www.cgtn.com/china",
    "https://www.cgtn.com/world",
  ]

  rule {
    id            = "feeds"
    hosts         = ["www.cgtn.com"]
    allow         = ["^/subscribe/rss/section/[a-z-]+\\.xml$"]
    content_types = ["xml"]
  }

  rule {
    id            = "articles"
    hosts         = ["news.cgtn.com"]
    allow         = ["^/news/\\d{4}-\\d{2}-\\d{2}/[^/]+/(p|index)\\.html(\\?.*)?$"]
    content_types = ["html"]
    extractors    = ["article", "comment"]
  }

  rule {
    id            = "sections"
    hosts         = ["www.cgtn.com"]
    allow         = ["^/(china|world|business|tech|sports|culture|opinions)/?$"]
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
        value    = "h1.news-title"
        priority = 10
      }
      selector {
        kind     = "attr"
        value    = "meta[property='og:title']@content"
        priority = 1
      }
      selector {
        kind     = "jsonld"
        value    = "$..headline"
        priority = 1
      }
    }

    prop "description" {
      selector {
        kind     = "attr"
        value    = "meta[name='description']@content"
        priority = 1
      }
      selector {
        kind     = "attr"
        value    = "meta[property='og:description']@content"
        priority = 1
      }
    }

    prop "body" {
      type = "list(string)"
      selector {
        kind     = "css"
        value    = "div.text.en > p"
        priority = 10
      }
      selector {
        kind     = "css"
        value    = "div.text.en p"
        priority = 9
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
        kind     = "css"
        value    = ".news-author-name"
        priority = 10
      }
      selector {
        kind     = "jsonld"
        value    = "$[?(@['@type']=='ReportageNewsArticle' || @['@type']=='NewsArticle')].author..name"
        priority = 9
      }
      selector {
        kind     = "jsonld"
        value    = "$..author..name"
        priority = 1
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
        kind     = "jsonld"
        value    = "$[?(@['@type']=='ReportageNewsArticle' || @['@type']=='NewsArticle')].datePublished"
        priority = 10
        transform "date" {
        }
      }
      selector {
        kind     = "attr"
        value    = "meta[property='article:published_time']@content"
        priority = 1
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
        kind     = "jsonld"
        value    = "$[?(@['@type']=='ReportageNewsArticle' || @['@type']=='NewsArticle')].dateModified"
        priority = 10
        transform "date" {
        }
      }
      selector {
        kind     = "attr"
        value    = "meta[property='article:modified_time']@content"
        priority = 1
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
